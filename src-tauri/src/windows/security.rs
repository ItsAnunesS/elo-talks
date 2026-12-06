//! Current-user ACLs and DPAPI. No machine-wide or plaintext secret fallback.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    System::Threading::*,
};
pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}
pub fn file_path(path: &Path) -> Result<Vec<u16>> {
    // Keep filesystem operations independent of MAX_PATH without resolving links
    // or requiring an atomic replacement destination to exist.
    let absolute = std::path::absolute(path)?;
    match absolute.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _) => Ok(wide(&absolute)),
            Prefix::Disk(_) => {
                let mut extended = OsString::from(r"\\?\");
                extended.push(&absolute);
                Ok(wide(extended))
            }
            Prefix::UNC(_, _) => {
                let mut extended = wide(r"\\?\UNC\");
                extended.pop();
                extended.extend_from_slice(&wide(&absolute)[2..]);
                Ok(extended)
            }
            _ => anyhow::bail!("Unsupported local filesystem path"),
        },
        _ => anyhow::bail!("Absolute local filesystem path required"),
    }
}
pub struct Handle(pub HANDLE);
impl Handle {
    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.0, INFINITE);
        }
    }
}
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
pub struct Descriptor(pub PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
pub fn sid() -> Result<String> {
    unsafe {
        let mut token = std::ptr::null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "Windows user token unavailable"
        );
        let token = Handle(token);
        let mut length = 0;
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut length);
        ensure!(
            length > 0 && length < 65536,
            "Windows user identity unavailable"
        );
        let mut bytes = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
        ensure!(
            GetTokenInformation(
                token.0,
                TokenUser,
                bytes.as_mut_ptr().cast(),
                length,
                &mut length
            ) != 0,
            "Windows user identity unavailable"
        );
        let user = &*bytes.as_ptr().cast::<TOKEN_USER>();
        let mut text = std::ptr::null_mut();
        ensure!(
            ConvertSidToStringSidW(user.User.Sid, &mut text) != 0,
            "Windows user identity unavailable"
        );
        let mut count = 0;
        while *text.add(count) != 0 {
            count += 1;
        }
        let result = String::from_utf16(std::slice::from_raw_parts(text, count))?;
        LocalFree(text.cast());
        Ok(result)
    }
}
pub fn descriptor() -> Result<Descriptor> {
    let text = wide(format!("D:P(A;OICI;FA;;;{})(A;OICI;FA;;;SY)", sid()?));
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
        "Windows access controls unavailable"
    );
    Ok(Descriptor(descriptor))
}
pub fn protect(path: &Path) -> Result<()> {
    let descriptor = descriptor()?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = std::ptr::null_mut();
    ensure!(
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
            != 0
            && present != 0,
        "Windows access controls unavailable"
    );
    let name = file_path(path)?;
    let status = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            acl,
            std::ptr::null_mut(),
        )
    };
    ensure!(
        status == ERROR_SUCCESS,
        "Could not protect local application data (Windows error {status})"
    );
    Ok(())
}
pub fn dpapi(bytes: &[u8], entropy: &[u8], encrypt: bool) -> Result<zeroize::Zeroizing<Vec<u8>>> {
    use windows_sys::Win32::Security::Cryptography::*;
    ensure!(
        bytes.len() <= 1024 * 1024 && entropy.len() <= 1024,
        "Secret exceeds size limit"
    );
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr() as *mut u8,
    };
    let mut output: CRYPT_INTEGER_BLOB = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    ensure!(
        ok != 0,
        "Windows secure storage is unavailable. Use your master password."
    );
    let result = zeroize::Zeroizing::new(
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec(),
    );
    unsafe {
        std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        LocalFree(output.pbData.cast());
    }
    Ok(result)
}
pub fn executable(pid: u32) -> Result<std::path::PathBuf> {
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        ensure!(!process.0.is_null(), "Local process identity unavailable");
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        ensure!(
            QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) != 0,
            "Local process identity unavailable"
        );
        Ok(std::path::PathBuf::from(
            String::from_utf16(&path[..length as usize]).context("Invalid executable path")?,
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dpapi_requires_matching_vault_context_and_rejects_tampering() {
        let plain = b"synthetic key material";
        let encrypted = super::dpapi(plain, b"vault-one", true).unwrap();
        assert_ne!(&encrypted[..], plain);
        assert_eq!(
            &super::dpapi(&encrypted, b"vault-one", false).unwrap()[..],
            plain
        );
        assert!(super::dpapi(&encrypted, b"vault-two", false).is_err());
        let mut changed = encrypted.to_vec();
        changed[0] ^= 1;
        assert!(super::dpapi(&changed, b"vault-one", false).is_err());
        assert!(super::dpapi(&vec![0; 1024 * 1024 + 1], b"vault-one", true).is_err());
    }
}
