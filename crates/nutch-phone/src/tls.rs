//! The encryption. Neither side has a certificate anyone else vouches for:
//! while pairing any is taken and the user compares a code, and from then on
//! only that very one.

use std::io;
use std::sync::Arc;

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, ring as provider, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, Connection, DigitallySignedStruct,
    DistinguishedName as Issuer, Error, ServerConfig, ServerConnection, SignatureScheme,
};

fn other(err: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(err)
}

/// A key and a certificate for it that carries this computer's id, both DER.
pub fn new_certificate(id: &str) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(other)?;
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, id);
    name.push(DnType::OrganizationName, "Nutch");
    name.push(DnType::OrganizationalUnitName, "KDE Connect");
    params.distinguished_name = name;
    // Phones refuse one that is not valid yet by their own clock, or no longer.
    params.not_before = rcgen::date_time_ymd(2020, 1, 1);
    params.not_after = rcgen::date_time_ymd(2060, 1, 1);
    let certificate = params.self_signed(&key).map_err(other)?;
    Ok((certificate.der().to_vec(), key.serialize_der()))
}

/// The public key of a certificate (DER), which the pairing code is made of.
pub fn public_key(certificate: &[u8]) -> io::Result<Vec<u8>> {
    let der = CertificateDer::from(certificate);
    let parsed = ParsedCertificate::try_from(&der).map_err(other)?;
    Ok(parsed.subject_public_key_info().to_vec())
}

/// Takes one certificate, or any when none is known yet.
#[derive(Debug)]
struct Pinned {
    expected: Option<Vec<u8>>,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    fn check(&self, certificate: &CertificateDer<'_>) -> Result<(), Error> {
        match &self.expected {
            Some(expected) if expected.as_slice() != certificate.as_ref() => Err(
                Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure),
            ),
            _ => Ok(()),
        }
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.check(certificate)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[Issuer] {
        &[]
    }

    fn verify_client_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        self.check(certificate)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        ServerCertVerifier::verify_tls12_signature(self, message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        ServerCertVerifier::verify_tls13_signature(self, message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

/// This computer's side of every connection.
pub struct Ours {
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}

impl Ours {
    /// `expected` is the phone's certificate once it is paired.
    pub fn connection(&self, client: bool, expected: Option<Vec<u8>>) -> io::Result<Connection> {
        let provider = Arc::new(provider::default_provider());
        let pinned = Arc::new(Pinned {
            expected,
            provider: provider.clone(),
        });
        let chain = vec![CertificateDer::from(self.certificate.clone())];
        let key = PrivatePkcs8KeyDer::from(self.key.clone()).into();
        if client {
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(other)?
                .dangerous()
                .with_custom_certificate_verifier(pinned)
                .with_client_auth_cert(chain, key)
                .map_err(other)?;
            // Nobody checks the name, but one has to be given.
            let name = ServerName::try_from("kdeconnect").map_err(other)?;
            let connection = ClientConnection::new(Arc::new(config), name).map_err(other)?;
            return Ok(connection.into());
        }
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(other)?
            .with_client_cert_verifier(pinned)
            .with_single_cert(chain, key)
            .map_err(other)?;
        let connection = ServerConnection::new(Arc::new(config)).map_err(other)?;
        Ok(connection.into())
    }
}
