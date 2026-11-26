//! A job object whose processes die with it, however the island ends.

use std::os::windows::io::AsRawHandle;
use std::process::Child;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::core::PCWSTR;

pub(crate) struct Job(HANDLE);

// SAFETY: job handles may be used from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; the calls made on it are thread safe.
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> windows::core::Result<Self> {
        // SAFETY: an unnamed job, whose handle is owned by the value; the
        // limit structure is passed with its size.
        unsafe {
            let job = Job(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            Ok(job)
        }
    }

    pub fn adopt(&self, child: &Child) {
        // SAFETY: both handles are open.
        let result =
            unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle().cast())) };
        if let Err(err) = result {
            log::warn!("a child process is outside its job: {err}");
        }
    }

    pub fn end_all(&self) {
        // SAFETY: our own job. Fails when it is empty on some builds, which is
        // fine.
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
