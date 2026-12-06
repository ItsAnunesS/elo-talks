//! Restrict process inspection before opening secrets. Administrators remain trusted.
use anyhow::{ensure, Result};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    System::Threading::*,
};
pub fn protect_secrets() -> Result<()> {
    protect(unsafe { GetCurrentProcess() })
}
pub fn protect_child(child: &std::process::Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    protect(child.as_raw_handle())
}
fn protect(process: HANDLE) -> Result<()> {
    let sid = crate::windows::security::sid()?;
    let text = crate::windows::security::wide(format!(
        "D:P(D;;0x007A;;;{sid})(A;;GA;;;{sid})(A;;GA;;;SY)"
    ));
    let mut descriptor = std::ptr::null_mut();
    ensure!(
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } != 0,
        "Process access controls unavailable"
    );
    let descriptor = crate::windows::security::Descriptor(descriptor);
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = std::ptr::null_mut();
    ensure!(
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
            != 0
            && present != 0,
        "Process access controls unavailable"
    );
    ensure!(
        unsafe {
            SetSecurityInfo(
                process,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl,
                std::ptr::null_mut(),
            )
        } == ERROR_SUCCESS,
        "Could not protect process memory"
    );
    Ok(())
}
