//! Bluetooth devices: those connected, those paired and those in range to
//! pair, followed through the device query API beneath `DeviceWatcher`. The
//! watcher takes its filter as text, and reading that text loads Windows
//! Search's language libraries, which keep 3 to 4 MB; here the filter is given
//! in parts.

use std::ffi::c_void;

use nutch_core::provider::Result;
use windows::Win32::Devices::DeviceQuery::{
    DEV_OBJECT, DEV_QUERY_RESULT_ACTION_DATA, DEVPROP_FILTER_EXPRESSION, DEVPROP_OPERATOR,
    DEVPROP_OPERATOR_AND_CLOSE, DEVPROP_OPERATOR_AND_OPEN, DEVPROP_OPERATOR_EQUALS,
    DEVPROP_OPERATOR_OR_CLOSE, DEVPROP_OPERATOR_OR_OPEN, DevCloseObjectQuery, DevCreateObjectQuery,
    DevObjectTypeAEP, DevQueryFlagUpdateResults, DevQueryResultAdd, DevQueryResultRemove,
    DevQueryResultStateChange, DevQueryResultUpdate, DevQueryStateAborted,
    DevQueryStateEnumCompleted, HDEVQUERY,
};
use windows::Win32::Devices::Properties::{
    DEVPROP_BOOLEAN, DEVPROP_FALSE, DEVPROP_STORE_SYSTEM, DEVPROP_TRUE, DEVPROP_TYPE_BOOLEAN,
    DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT16, DEVPROPCOMPKEY,
    DEVPROPERTY,
};
use windows::Win32::Foundation::{DEVPROPKEY, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Devices_Aep_Bluetooth_Cod_Major, PKEY_Devices_Aep_IsConnected, PKEY_Devices_Aep_IsPaired,
    PKEY_Devices_Aep_ProtocolId, PKEY_ItemNameDisplay,
};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::core::{GUID, PCWSTR, w};

/// The protocol ids of Classic and Low Energy endpoints.
pub const PROTOCOLS: [GUID; 2] = [
    GUID::from_u128(0xE0CBF06C_CD8B_4647_BB8A_263B43F0F974),
    GUID::from_u128(0xBB7BB05E_5972_42B5_94FC_76EAA7084D49),
];

/// The device battery level, present only where Windows knows it.
const BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
    pid: 2,
};

/// The major device class of headsets, speakers and the like.
const AUDIO_VIDEO: u16 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Connected,
    Paired,
    /// Not paired and in range. The radio searches for as long as this is
    /// followed.
    Nearby,
}

#[derive(Debug)]
pub enum Change {
    Added {
        id: String,
        name: String,
        battery: Option<u8>,
        /// Whether its class is audio and video. Only Classic devices have one.
        audio: bool,
    },
    Battery {
        id: String,
        percent: u8,
    },
    Removed {
        id: String,
    },
    /// Everything there is so far has been added.
    Listed,
}

type Tell = Box<dyn Fn(Change) + Send + Sync>;

/// An open query. Dropping it waits for a running callback and ends it.
pub struct Devices {
    query: HDEVQUERY,
    tell: *mut Tell,
}

fn key(key: PROPERTYKEY) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: key.fmtid,
        pid: key.pid,
    }
}

fn whole(key: DEVPROPKEY) -> DEVPROPCOMPKEY {
    DEVPROPCOMPKEY {
        Key: key,
        Store: DEVPROP_STORE_SYSTEM,
        LocaleName: PCWSTR::null(),
    }
}

fn equals(key: DEVPROPKEY, mut property: DEVPROPERTY) -> DEVPROP_FILTER_EXPRESSION {
    property.CompKey = whole(key);
    DEVPROP_FILTER_EXPRESSION {
        Operator: DEVPROP_OPERATOR_EQUALS,
        Property: property,
    }
}

fn bracket(operator: DEVPROP_OPERATOR) -> DEVPROP_FILTER_EXPRESSION {
    DEVPROP_FILTER_EXPRESSION {
        Operator: operator,
        ..Default::default()
    }
}

fn boolean(value: &DEVPROP_BOOLEAN) -> DEVPROPERTY {
    DEVPROPERTY {
        Type: DEVPROP_TYPE_BOOLEAN,
        BufferSize: size_of_val(value) as u32,
        Buffer: std::ptr::from_ref(value).cast_mut().cast(),
        ..Default::default()
    }
}

impl Devices {
    /// Follows `which` devices of one of [`PROTOCOLS`]. `tell` is called on a
    /// thread of the system's.
    pub fn new(
        protocol: GUID,
        which: Which,
        tell: impl Fn(Change) + Send + Sync + 'static,
    ) -> Result<Self> {
        let mut inquiry = PROPERTYKEY::default();
        // SAFETY: a static name and a valid out pointer.
        unsafe {
            PSGetPropertyKeyFromName(
                w!("System.Devices.Aep.Bluetooth.IssueInquiry"),
                &mut inquiry,
            )?;
        }
        let (yes, no) = (DEVPROP_TRUE, DEVPROP_FALSE);
        let (state, wanted, search) = match which {
            Which::Connected => (PKEY_Devices_Aep_IsConnected, &yes, &no),
            Which::Paired => (PKEY_Devices_Aep_IsPaired, &yes, &no),
            Which::Nearby => (PKEY_Devices_Aep_IsPaired, &no, &yes),
        };
        // What `GetDeviceSelectorFromConnectionStatus` and
        // `GetDeviceSelectorFromPairingState` say in words. The last part tells
        // the radio whether to search for devices nearby. A bracket beside a
        // bare condition is refused, so one encloses everything.
        let filter = [
            bracket(DEVPROP_OPERATOR_AND_OPEN),
            equals(
                key(PKEY_Devices_Aep_ProtocolId),
                DEVPROPERTY {
                    Type: DEVPROP_TYPE_GUID,
                    BufferSize: size_of::<GUID>() as u32,
                    Buffer: (&raw const protocol).cast_mut().cast(),
                    ..Default::default()
                },
            ),
            bracket(DEVPROP_OPERATOR_OR_OPEN),
            equals(key(state), boolean(wanted)),
            equals(key(inquiry), boolean(search)),
            bracket(DEVPROP_OPERATOR_OR_CLOSE),
            bracket(DEVPROP_OPERATOR_AND_CLOSE),
        ];
        let properties = [
            whole(key(PKEY_ItemNameDisplay)),
            whole(BATTERY),
            whole(key(PKEY_Devices_Aep_Bluetooth_Cod_Major)),
        ];
        let tell: *mut Tell = Box::into_raw(Box::new(Box::new(tell)));
        // SAFETY: the filter and its values outlive the call, which copies
        // them; the context lives until the query is closed.
        let query = unsafe {
            DevCreateObjectQuery(
                DevObjectTypeAEP,
                DevQueryFlagUpdateResults.0 as u32,
                Some(&properties),
                Some(&filter),
                Some(changed),
                Some(tell.cast_const().cast()),
            )
        };
        match query {
            Ok(query) => Ok(Devices { query, tell }),
            Err(err) => {
                // SAFETY: no query took the context.
                drop(unsafe { Box::from_raw(tell) });
                Err(err.into())
            }
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: closing waits for a running callback, so nothing uses the
        // context afterwards. Not called from the callback.
        unsafe {
            DevCloseObjectQuery(self.query);
            drop(Box::from_raw(self.tell));
        }
    }
}

unsafe extern "system" fn changed(
    _: HDEVQUERY,
    context: *const c_void,
    data: *const DEV_QUERY_RESULT_ACTION_DATA,
) {
    // SAFETY: the context is the boxed function, alive until the query is
    // closed; the data and the union's part for its action are valid during
    // the call.
    unsafe {
        let (tell, data) = (&*context.cast::<Tell>(), &*data);
        if data.Action == DevQueryResultStateChange {
            // An aborted query lists nothing more.
            if data.Data.State == DevQueryStateAborted {
                log::warn!("bluetooth: the device query ended");
                tell(Change::Listed);
            } else if data.Data.State == DevQueryStateEnumCompleted {
                tell(Change::Listed);
            }
            return;
        }
        let object = &data.Data.DeviceObject;
        let Ok(id) = object.pszObjectId.to_string() else {
            return;
        };
        if data.Action == DevQueryResultAdd {
            let name = property(object, key(PKEY_ItemNameDisplay)).and_then(text);
            if let Some(name) = name.filter(|name| !name.is_empty()) {
                let battery = property(object, BATTERY).and_then(percent);
                let audio = property(object, key(PKEY_Devices_Aep_Bluetooth_Cod_Major))
                    .and_then(number)
                    == Some(AUDIO_VIDEO);
                tell(Change::Added {
                    id,
                    name,
                    battery,
                    audio,
                });
            }
        } else if data.Action == DevQueryResultUpdate {
            if let Some(percent) = property(object, BATTERY).and_then(percent) {
                tell(Change::Battery { id, percent });
            }
        } else if data.Action == DevQueryResultRemove {
            tell(Change::Removed { id });
        }
    }
}

/// # Safety
/// The object's properties must be valid.
unsafe fn property(object: &DEV_OBJECT, key: DEVPROPKEY) -> Option<&DEVPROPERTY> {
    if object.pProperties.is_null() {
        return None;
    }
    // SAFETY: as many properties as the object says.
    let all =
        unsafe { std::slice::from_raw_parts(object.pProperties, object.cPropertyCount as usize) };
    all.iter().find(|property| property.CompKey.Key == key)
}

fn text(property: &DEVPROPERTY) -> Option<String> {
    if property.Type != DEVPROP_TYPE_STRING || property.Buffer.is_null() {
        return None;
    }
    // SAFETY: a string property holds UTF-16 of the size it says.
    let text = unsafe {
        std::slice::from_raw_parts(
            property.Buffer.cast::<u16>(),
            property.BufferSize as usize / 2,
        )
    };
    Some(
        String::from_utf16_lossy(text)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

fn percent(property: &DEVPROPERTY) -> Option<u8> {
    if property.Type != DEVPROP_TYPE_BYTE || property.BufferSize < 1 || property.Buffer.is_null() {
        return None;
    }
    // SAFETY: a byte property holds one byte.
    Some(unsafe { *property.Buffer.cast::<u8>() }).filter(|percent| *percent <= 100)
}

fn number(property: &DEVPROPERTY) -> Option<u16> {
    if property.Type != DEVPROP_TYPE_UINT16 || property.BufferSize < 2 || property.Buffer.is_null()
    {
        return None;
    }
    // SAFETY: such a property holds two bytes, wherever they are aligned.
    Some(unsafe { property.Buffer.cast::<u16>().read_unaligned() })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    #[test]
    #[ignore = "needs Bluetooth, which CI images lack"]
    fn windows_takes_the_query_and_finishes_the_list() {
        // SAFETY: once on this thread, held until the process ends.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        for which in [Which::Connected, Which::Paired, Which::Nearby] {
            for protocol in PROTOCOLS {
                let (tx, rx) = mpsc::channel();
                let _query = Devices::new(protocol, which, move |change| {
                    let _ = tx.send(change);
                })
                .unwrap();
                while !matches!(
                    rx.recv_timeout(Duration::from_secs(60)).unwrap(),
                    Change::Listed
                ) {}
            }
        }
    }

    #[test]
    fn reads_only_properties_of_the_right_kind() {
        let mut name: Vec<u16> = "Buds\0".encode_utf16().collect();
        let mut level = 80u8;
        let string = DEVPROPERTY {
            Type: DEVPROP_TYPE_STRING,
            BufferSize: 10,
            Buffer: name.as_mut_ptr().cast(),
            ..Default::default()
        };
        let byte = DEVPROPERTY {
            Type: DEVPROP_TYPE_BYTE,
            BufferSize: 1,
            Buffer: (&raw mut level).cast(),
            ..Default::default()
        };
        let mut class = AUDIO_VIDEO;
        let short = DEVPROPERTY {
            Type: DEVPROP_TYPE_UINT16,
            BufferSize: 2,
            Buffer: (&raw mut class).cast(),
            ..Default::default()
        };
        assert_eq!(number(&short), Some(AUDIO_VIDEO));
        assert_eq!(number(&byte), None);
        assert_eq!(text(&string).as_deref(), Some("Buds"));
        assert_eq!(percent(&byte), Some(80));
        assert_eq!(text(&byte), None);
        assert_eq!(percent(&string), None);
        assert_eq!(percent(&DEVPROPERTY::default()), None);
    }
}
