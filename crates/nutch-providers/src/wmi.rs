//! A small part of WMI: connecting to a namespace and reading properties.

use nutch_core::provider::Result;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VariantToUInt32};
use windows::Win32::System::Wmi::{IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator};
use windows::core::{BSTR, HSTRING, PCWSTR};

/// The services of a namespace such as `ROOT\WMI`. The thread must have COM
/// initialized.
pub fn connect(namespace: &str) -> Result<IWbemServices> {
    // SAFETY: plain COM calls with valid strings.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let none = BSTR::new();
        let services =
            locator.ConnectServer(&BSTR::from(namespace), &none, &none, &none, 0, &none, None)?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(services)
    }
}

/// A property read as an unsigned number.
pub fn number(object: &IWbemClassObject, name: &str) -> Option<u32> {
    let name = HSTRING::from(name);
    let mut value = VARIANT::default();
    // SAFETY: valid name and out variant; the variant is cleared on drop.
    unsafe {
        object
            .Get(PCWSTR(name.as_ptr()), 0, &mut value, None, None)
            .ok()?;
        VariantToUInt32(&value).ok()
    }
}
