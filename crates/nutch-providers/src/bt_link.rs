//! Connecting and disconnecting a paired Bluetooth device. WinRT has no call
//! for either: audio devices are connected through their audio driver's
//! one-shot property, as Windows' own Sound settings do, and any device is
//! dropped through the radio.

use nutch_core::provider::Result;
use windows::Win32::Devices::Bluetooth::{
    BLUETOOTH_FIND_RADIO_PARAMS, BluetoothFindFirstRadio, BluetoothFindRadioClose,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, IDeviceTopology, IMMDeviceEnumerator, MMDeviceEnumerator, eAll,
};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_RECONNECT,
    KSPROPSETID_BtAudio,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

use crate::audio::{name_of, take};

/// `IOCTL_BTH_DISCONNECT_DEVICE`.
const DISCONNECT: u32 = 0x0041_000C;
/// `KSPROPERTY_TYPE_GET`.
const GET: u32 = 1;
/// `DEVICE_STATEMASK_ALL`: a disconnected headset is an unplugged endpoint.
const EVERY_STATE: DEVICE_STATE = DEVICE_STATE(0xF);

/// Asks the audio driver to connect the device called `name`.
pub fn connect_audio(name: &str) -> Result<()> {
    let mut asked = false;
    // SAFETY: plain COM calls on live interfaces; the property takes no data.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = enumerator.EnumAudioEndpoints(eAll, EVERY_STATE)?;
        for index in 0..endpoints.GetCount()? {
            let Ok(endpoint) = endpoints.Item(index) else {
                continue;
            };
            // Endpoints are called such as "Headphones (the device)".
            if !name_of(&endpoint).is_some_and(|full| full.contains(name)) {
                continue;
            }
            let driver = (|| -> Result<IKsControl> {
                let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
                let id = take(topology.GetConnector(0)?.GetDeviceIdConnectedTo()?);
                let id = windows::core::HSTRING::from(id);
                let device = enumerator.GetDevice(PCWSTR(id.as_ptr()))?;
                Ok(device.Activate(CLSCTX_ALL, None)?)
            })();
            let Ok(driver) = driver else { continue };
            let property = KSIDENTIFIER {
                Anonymous: KSIDENTIFIER_0 {
                    Anonymous: KSIDENTIFIER_0_0 {
                        Set: KSPROPSETID_BtAudio,
                        Id: KSPROPERTY_ONESHOT_RECONNECT.0 as u32,
                        Flags: GET,
                    },
                },
            };
            let mut returned = 0;
            let result = driver.KsProperty(
                &property,
                size_of::<KSIDENTIFIER>() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
            );
            match result {
                Ok(()) => asked = true,
                Err(err) => log::debug!("bluetooth audio connect: {err}"),
            }
        }
    }
    if asked {
        Ok(())
    } else {
        Err("no audio driver took the request".into())
    }
}

/// Drops the link to the device at `address`.
pub fn disconnect(address: u64) -> Result<()> {
    let parameters = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio = HANDLE::default();
    // SAFETY: valid pointers; both handles are closed. The request reads the
    // eight bytes of the address.
    unsafe {
        let search = BluetoothFindFirstRadio(&parameters, &mut radio)?;
        let mut returned = 0;
        let result = DeviceIoControl(
            radio,
            DISCONNECT,
            Some((&raw const address).cast()),
            size_of::<u64>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(radio);
        let _ = BluetoothFindRadioClose(search);
        result?;
    }
    Ok(())
}
