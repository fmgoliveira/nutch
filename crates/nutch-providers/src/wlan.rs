//! The Native Wi-Fi calls behind the network provider: the signal, the list of
//! networks and joining, leaving and forgetting them.

use std::ffi::c_void;

use nutch_core::secret::Secret;
use nutch_core::wifi::{Network, Security, profile_xml, tidy};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA3_SAE, DOT11_SSID,
    WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_ATTRIBUTES,
    WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanConnect,
    WlanDeleteProfile, WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetAvailableNetworkList, WlanOpenHandle, WlanQueryInterface, WlanScan, WlanSetProfile,
    dot11_BSS_type_infrastructure, wlan_connection_mode_profile, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows::core::{GUID, HSTRING, PCWSTR};

const ERROR_ACCESS_DENIED: u32 = 5;

/// Why the list cannot be had.
pub enum Failure {
    /// Windows wants the location permission for it.
    Denied,
    Other(u32),
}

/// A WLAN client handle, closed on drop (which also ends its notifications).
pub struct Wlan(pub HANDLE);

impl Wlan {
    pub fn open() -> Option<Self> {
        let mut version = 0;
        let mut handle = HANDLE::default();
        // SAFETY: valid out pointers.
        let status = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
        (status == 0).then_some(Wlan(handle))
    }

    /// Every interface, and whether it is connected.
    fn interfaces(&self) -> Vec<(GUID, bool)> {
        // SAFETY: the list is allocated by the API and freed after it is read.
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(self.0, None, &mut list) != 0 || list.is_null() {
                return Vec::new();
            }
            let count = (*list).dwNumberOfItems as usize;
            let found = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count)
                .iter()
                .map(|interface| {
                    (
                        interface.InterfaceGuid,
                        interface.isState == wlan_interface_state_connected,
                    )
                })
                .collect();
            WlanFreeMemory(list.cast());
            found
        }
    }

    /// The interface used for joining: the first one.
    fn interface(&self) -> Option<GUID> {
        self.interfaces().first().map(|&(guid, _)| guid)
    }

    /// The signal of the first connected interface, if Windows will tell.
    pub fn quality(&self) -> Option<u8> {
        self.connected().map(|(_, quality)| quality)
    }

    /// The network name and signal of the first connected interface, if
    /// Windows will tell.
    pub fn connected(&self) -> Option<(String, u8)> {
        let (guid, _) = self.interfaces().into_iter().find(|&(_, on)| on)?;
        // SAFETY: the answer is allocated by the API, read only if large
        // enough, and freed.
        unsafe {
            let mut size = 0;
            let mut data: *mut c_void = std::ptr::null_mut();
            let status = WlanQueryInterface(
                self.0,
                &guid,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            );
            if status != 0 || data.is_null() {
                return None;
            }
            let found = (size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>()).then(|| {
                let attributes = &*data.cast::<WLAN_CONNECTION_ATTRIBUTES>();
                let association = &attributes.wlanAssociationAttributes;
                let ssid = &association.dot11Ssid;
                let length = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                (
                    String::from_utf8_lossy(&ssid.ucSSID[..length]).into_owned(),
                    association.wlanSignalQuality.min(100) as u8,
                )
            });
            WlanFreeMemory(data);
            found
        }
    }

    /// Asks the adapter to look around; a notification says when it has.
    pub fn scan(&self) {
        if let Some(guid) = self.interface() {
            // SAFETY: our handle and an interface it listed.
            let status = unsafe { WlanScan(self.0, &guid, None, None, None) };
            if status != 0 {
                log::debug!("wifi scan: error {status}");
            }
        }
    }

    /// The networks the last look found.
    pub fn networks(&self) -> Result<Vec<Network>, Failure> {
        let Some(guid) = self.interface() else {
            return Ok(Vec::new());
        };
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        // SAFETY: valid out pointer; the list is freed after it is read.
        unsafe {
            let status = WlanGetAvailableNetworkList(self.0, &guid, 0, None, &mut list);
            if status == ERROR_ACCESS_DENIED {
                return Err(Failure::Denied);
            }
            if status != 0 || list.is_null() {
                return Err(Failure::Other(status));
            }
            let count = (*list).dwNumberOfItems as usize;
            let entries = std::slice::from_raw_parts((*list).Network.as_ptr(), count);
            let found = entries
                .iter()
                .map(|entry| {
                    let security = if !entry.bSecurityEnabled.as_bool() {
                        Security::Open
                    } else if entry.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_RSNA_PSK {
                        Security::Wpa2
                    } else if entry.dot11DefaultAuthAlgorithm == DOT11_AUTH_ALGO_WPA3_SAE {
                        Security::Wpa3
                    } else {
                        Security::Other
                    };
                    let length =
                        (entry.dot11Ssid.uSSIDLength as usize).min(entry.dot11Ssid.ucSSID.len());
                    let end = entry
                        .strProfileName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(0);
                    let profile = String::from_utf16_lossy(&entry.strProfileName[..end]);
                    Network {
                        ssid: String::from_utf8_lossy(&entry.dot11Ssid.ucSSID[..length])
                            .into_owned(),
                        quality: entry.wlanSignalQuality.min(100) as u8,
                        security,
                        profile: (!profile.is_empty()).then_some(profile),
                        connected: entry.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                    }
                })
                .collect();
            WlanFreeMemory(list.cast());
            Ok(tidy(found))
        }
    }

    /// Saves the profile that joins `network`, with a password if it needs
    /// one. Returns the profile's name.
    pub fn save(&self, network: &Network, password: Option<&Secret>) -> Result<String, String> {
        let guid = self.interface().ok_or("no Wi-Fi adapter")?;
        let xml = profile_xml(&network.ssid, network.security, password)
            .ok_or("the password must have 8 to 63 characters")?;
        let xml = HSTRING::from(xml);
        let mut reason = 0;
        // SAFETY: valid strings and out pointer; the profile replaces one of
        // the same name.
        let status =
            unsafe { WlanSetProfile(self.0, &guid, 0, &xml, None, true, None, &mut reason) };
        if status != 0 {
            return Err(format!("error {status}, reason {reason}"));
        }
        Ok(network.ssid.clone())
    }

    /// Starts joining with a saved profile; the result comes as a
    /// notification.
    pub fn connect(&self, profile: &str) -> Result<(), String> {
        let guid = self.interface().ok_or("no Wi-Fi adapter")?;
        let name = HSTRING::from(profile);
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            pDot11Ssid: std::ptr::null_mut::<DOT11_SSID>(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        // SAFETY: the parameters and their string outlive the call.
        let status = unsafe { WlanConnect(self.0, &guid, &parameters, None) };
        if status != 0 {
            return Err(format!("error {status}"));
        }
        Ok(())
    }

    pub fn disconnect(&self) {
        if let Some(guid) = self.interface() {
            // SAFETY: our handle and an interface it listed.
            let status = unsafe { WlanDisconnect(self.0, &guid, None) };
            if status != 0 {
                log::warn!("wifi disconnect: error {status}");
            }
        }
    }

    pub fn forget(&self, profile: &str) {
        if let Some(guid) = self.interface() {
            let name = HSTRING::from(profile);
            // SAFETY: a valid string.
            let status = unsafe { WlanDeleteProfile(self.0, &guid, &name, None) };
            if status != 0 {
                log::warn!("wifi forget: error {status}");
            }
        }
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}
