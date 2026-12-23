//! What is kept between runs: this computer's key and the paired phones.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::identity::valid_id;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    /// Its certificate (DER). Only the holder of its key gets in.
    #[serde(with = "encoded")]
    pub certificate: Vec<u8>,
    /// An older version than last time is refused.
    pub version: i64,
    /// Where it was last, to knock there first.
    #[serde(default)]
    pub address: Option<std::net::Ipv4Addr>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Kept {
    /// This computer's id, also the name in its certificate.
    pub id: String,
    #[serde(with = "encoded")]
    pub certificate: Vec<u8>,
    /// The private key (PKCS #8).
    #[serde(with = "encoded")]
    pub key: Vec<u8>,
    #[serde(default)]
    pub paired: Vec<Paired>,
}

impl Kept {
    pub fn find(&self, id: &str) -> Option<&Paired> {
        self.paired.iter().find(|paired| paired.id == id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Paired> {
        self.paired.iter_mut().find(|paired| paired.id == id)
    }
}

pub struct Store {
    path: PathBuf,
    pub kept: Kept,
}

impl Store {
    /// Reads `phone.json` in `folder`, or starts a new one. A file that cannot
    /// be read is kept aside, since the phones in it would have to pair again.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let path = folder.join("phone.json");
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Kept>(&bytes) {
                Ok(kept) if valid_id(&kept.id) => return Ok(Self { path, kept }),
                _ => {
                    log::warn!("phone: phone.json is damaged, starting over");
                    fs::rename(&path, path.with_extension("json.bad"))?;
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        fs::create_dir_all(folder)?;
        let id = new_id()?;
        let (certificate, key) = crate::tls::new_certificate(&id)?;
        let store = Self {
            path,
            kept: Kept {
                id,
                certificate,
                key,
                paired: Vec::new(),
            },
        };
        store.save()?;
        Ok(store)
    }

    pub fn save(&self) -> io::Result<()> {
        let part = self.path.with_extension("json.part");
        fs::write(&part, serde_json::to_vec_pretty(&self.kept)?)?;
        fs::rename(&part, &self.path)
    }
}

/// Whether a phone has been paired, without starting anything.
pub fn has_phone(folder: &Path) -> bool {
    fs::read(folder.join("phone.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok())
        .is_some_and(|kept| !kept.paired.is_empty())
}

fn new_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("no random numbers"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

mod encoded {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        STANDARD.decode(text).map_err(D::Error::custom)
    }
}
