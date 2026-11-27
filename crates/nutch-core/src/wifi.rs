//! The Wi-Fi networks in range, and what the Controls view can do with them.

use crate::secret::Secret;

/// How a network is protected, as far as joining it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2 with a password.
    Wpa2,
    /// WPA3 with a password.
    Wpa3,
    /// Anything else (a company sign-in, say), which Windows' own settings
    /// must set up.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub ssid: String,
    /// 0 to 100.
    pub quality: u8,
    pub security: Security,
    /// The name of its saved profile, if it has one.
    pub profile: Option<String>,
    pub connected: bool,
}

impl Network {
    pub fn secured(&self) -> bool {
        self.security != Security::Open
    }

    /// Whether joining it first needs a password typed.
    pub fn needs_password(&self) -> bool {
        self.profile.is_none() && matches!(self.security, Security::Wpa2 | Security::Wpa3)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// The connected one first, then the saved ones, then by signal.
    pub networks: Vec<Network>,
    /// Windows will not list networks without access to the location.
    pub denied: bool,
    /// A network being joined.
    pub joining: Option<String>,
    /// The last network that could not be joined.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Look around now, and report what is there.
    Scan,
    /// Join a network: with its saved profile, or with this password.
    Connect {
        ssid: String,
        password: Option<Secret>,
    },
    Disconnect,
    /// Delete the saved profile of this network.
    Forget(String),
}

/// One entry per name: the strongest, keeping what the others know.
pub fn tidy(found: Vec<Network>) -> Vec<Network> {
    let mut networks: Vec<Network> = Vec::new();
    for network in found {
        if network.ssid.is_empty() {
            continue;
        }
        match networks.iter_mut().find(|n| n.ssid == network.ssid) {
            Some(known) => {
                known.quality = known.quality.max(network.quality);
                known.connected |= network.connected;
                if known.profile.is_none() {
                    known.profile = network.profile;
                }
            }
            None => networks.push(network),
        }
    }
    networks.sort_by(|a, b| {
        (b.connected, b.profile.is_some(), b.quality, &a.ssid).cmp(&(
            a.connected,
            a.profile.is_some(),
            a.quality,
            &b.ssid,
        ))
    });
    networks
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The profile Windows saves to join a network by name. `None` for security
/// it cannot be written for, or a password the standard does not allow.
pub fn profile_xml(ssid: &str, security: Security, password: Option<&Secret>) -> Option<String> {
    let name = escape(ssid);
    let (authentication, encryption) = match security {
        Security::Open => ("open", "none"),
        Security::Wpa2 => ("WPA2PSK", "AES"),
        Security::Wpa3 => ("WPA3SAE", "AES"),
        Security::Other => return None,
    };
    let key = match security {
        Security::Open => String::new(),
        _ => {
            let password = password?.reveal();
            let kind = match password.len() {
                64 if password.chars().all(|c| c.is_ascii_hexdigit()) => "networkKey",
                8..=63 => "passPhrase",
                _ => return None,
            };
            format!(
                "<sharedKey><keyType>{kind}</keyType><protected>false</protected>\
                 <keyMaterial>{}</keyMaterial></sharedKey>",
                escape(password)
            )
        }
    };
    Some(format!(
        "<?xml version=\"1.0\"?>\
         <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
         <name>{name}</name><SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig>\
         <connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security><authEncryption><authentication>{authentication}</authentication>\
         <encryption>{encryption}</encryption><useOneX>false</useOneX></authEncryption>\
         {key}</security></MSM></WLANProfile>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(ssid: &str, quality: u8, saved: bool, connected: bool) -> Network {
        Network {
            ssid: ssid.into(),
            quality,
            security: Security::Wpa2,
            profile: saved.then(|| ssid.to_owned()),
            connected,
        }
    }

    #[test]
    fn lists_each_name_once_in_order() {
        let list = tidy(vec![
            network("far", 20, false, false),
            network("saved", 40, true, false),
            network("home", 50, true, true),
            network("far", 70, false, false),
            network("", 90, false, false),
            network("near", 80, false, false),
        ]);
        let shape: Vec<(&str, u8)> = list.iter().map(|n| (n.ssid.as_str(), n.quality)).collect();
        assert_eq!(
            shape,
            [("home", 50), ("saved", 40), ("near", 80), ("far", 70)]
        );
    }

    #[test]
    fn writes_a_profile_with_the_password_escaped() {
        let password = Secret::new("a<b&c>d1234");
        let xml = profile_xml("Café & Co", Security::Wpa2, Some(&password)).unwrap();
        assert!(xml.contains("<name>Café &amp; Co</name>"));
        assert!(xml.contains("<keyMaterial>a&lt;b&amp;c&gt;d1234</keyMaterial>"));
        assert!(xml.contains("WPA2PSK"));
        let short = Secret::new("short");
        assert_eq!(profile_xml("x", Security::Wpa2, Some(&short)), None);
        assert_eq!(profile_xml("x", Security::Wpa3, None), None);
        assert!(profile_xml("x", Security::Open, None).is_some());
        assert_eq!(profile_xml("x", Security::Other, Some(&password)), None);
    }
}
