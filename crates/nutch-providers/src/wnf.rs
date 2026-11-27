//! A subscription to a Windows Notification Facility state. The facility is
//! undocumented; only the fact of a change is used, never the data.

use std::ffi::c_void;

type Callback =
    unsafe extern "system" fn(u64, u32, *const c_void, *mut c_void, *const c_void, u32) -> i32;

windows::core::link!("ntdll.dll" "system" fn RtlSubscribeWnfStateChangeNotification(
    subscription: *mut *mut c_void,
    state: u64,
    change_stamp: u32,
    callback: Callback,
    context: *mut c_void,
    type_id: *const c_void,
    serialization_group: u32,
    flags: u32,
) -> i32);
windows::core::link!("ntdll.dll" "system" fn RtlUnsubscribeWnfStateChangeNotification(
    subscription: *mut c_void,
) -> i32);

type Handler = Box<dyn Fn() + Send + Sync>;

pub struct Subscription {
    handle: *mut c_void,
    /// Boxed twice so the callback can be given a thin pointer.
    context: *mut Handler,
}

unsafe extern "system" fn changed(
    _state: u64,
    _stamp: u32,
    _type: *const c_void,
    context: *mut c_void,
    _data: *const c_void,
    _length: u32,
) -> i32 {
    // SAFETY: the context is the handler `new` boxed, alive until it has
    // unsubscribed.
    let handler = unsafe { &*context.cast::<Handler>() };
    handler();
    0
}

impl Subscription {
    /// Calls `handler`, on a thread of the system's pool, when `state` changes.
    pub fn new(state: u64, handler: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let context = Box::into_raw(Box::new(Box::new(handler) as Handler));
        let mut handle = std::ptr::null_mut();
        // SAFETY: valid out pointer; `context` lives until the subscription
        // ends.
        let status = unsafe {
            RtlSubscribeWnfStateChangeNotification(
                &mut handle,
                state,
                0,
                changed,
                context.cast(),
                std::ptr::null(),
                0,
                0,
            )
        };
        if status != 0 {
            // SAFETY: nothing else holds it.
            drop(unsafe { Box::from_raw(context) });
            return Err(format!("status 0x{status:08X}"));
        }
        Ok(Self { handle, context })
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // SAFETY: ends the subscription `new` made, after which the handler is
        // unused.
        let status = unsafe { RtlUnsubscribeWnfStateChangeNotification(self.handle) };
        if status == 0 {
            // SAFETY: boxed by `new` and dropped once.
            drop(unsafe { Box::from_raw(self.context) });
        }
    }
}
