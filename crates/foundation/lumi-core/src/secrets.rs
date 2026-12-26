use windows::{
    Win32::{
        Foundation::{ERROR_INVALID_DATA, ERROR_NOT_FOUND},
        Security::Credentials::{
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
            CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
        },
    },
    core::{Error, HRESULT, PCWSTR, PWSTR, Result},
};

const MAX_BLOB_SIZE: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;
const CHUNK_MANIFEST_PREFIX: &[u8] = b"\0AETHER_CRED_CHUNKS_V1:";
const MAX_CHUNKS: usize = 64;
const E_INVALIDARG: HRESULT = HRESULT(0x8007_0057_u32 as i32);

fn target(name: &str) -> Result<Vec<u16>> {
    if name.is_empty() || name.contains('\0') {
        return Err(Error::from_hresult(E_INVALIDARG));
    }
    Ok(format!("Lumi:{name}")
        .encode_utf16()
        .chain([0])
        .collect())
}

fn chunk_target(name: &str, index: usize) -> Result<Vec<u16>> {
    if name.is_empty() || name.contains('\0') {
        return Err(Error::from_hresult(E_INVALIDARG));
    }
    Ok(format!("Lumi:{name}:chunk:{index}")
        .encode_utf16()
        .chain([0])
        .collect())
}

fn parse_manifest(bytes: &[u8]) -> Option<(usize, usize)> {
    let body = std::str::from_utf8(bytes.strip_prefix(CHUNK_MANIFEST_PREFIX)?).ok()?;
    let (count_str, total_len_str) = body.split_once(':')?;
    let count: usize = count_str.parse().ok()?;
    let total_len: usize = total_len_str.parse().ok()?;
    if count == 0 || count > MAX_CHUNKS || total_len > count.saturating_mul(MAX_BLOB_SIZE) {
        return None;
    }
    Some((count, total_len))
}

fn format_manifest(chunk_count: usize, total_len: usize) -> Vec<u8> {
    let mut manifest = Vec::with_capacity(CHUNK_MANIFEST_PREFIX.len() + 24);
    manifest.extend_from_slice(CHUNK_MANIFEST_PREFIX);
    manifest.extend_from_slice(format!("{chunk_count}:{total_len}").as_bytes());
    manifest
}

fn write_raw(target: &mut [u16], bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_BLOB_SIZE {
        return Err(Error::from_hresult(E_INVALIDARG));
    }
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }
}

fn read_raw(target: &[u16]) -> Result<Option<Vec<u8>>> {
    let mut value = std::ptr::null_mut();
    unsafe {
        match CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0, &mut value) {
            Ok(()) => {
                let credential = &*value;
                let bytes = if credential.CredentialBlobSize == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(
                        credential.CredentialBlob,
                        credential.CredentialBlobSize as usize,
                    )
                    .to_vec()
                };
                CredFree(value.cast());
                Ok(Some(bytes))
            }
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn delete_raw(target: &[u16]) -> Result<()> {
    match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0) } {
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

pub fn write(name: &str, secret: &[u8]) -> Result<()> {
    let mut primary = target(name)?;
    let old_chunk_count = read_raw(&primary)?
        .and_then(|bytes| parse_manifest(&bytes))
        .map_or(0, |(count, _)| count);

    if secret.len() <= MAX_BLOB_SIZE && !secret.starts_with(CHUNK_MANIFEST_PREFIX) {
        write_raw(&mut primary, secret)?;
        for stale_idx in 0..old_chunk_count {
            if let Ok(chunk_name) = chunk_target(name, stale_idx) {
                let _ = delete_raw(&chunk_name);
            }
        }
        return Ok(());
    }

    let chunks: Vec<&[u8]> = secret.chunks(MAX_BLOB_SIZE).collect();
    if chunks.is_empty() || chunks.len() > MAX_CHUNKS {
        return Err(Error::from_hresult(E_INVALIDARG));
    }

    for (idx, chunk) in chunks.iter().enumerate() {
        let mut chunk_name = chunk_target(name, idx)?;
        if let Err(error) = write_raw(&mut chunk_name, chunk) {
            for cleanup_idx in old_chunk_count..idx {
                if let Ok(target) = chunk_target(name, cleanup_idx) {
                    let _ = delete_raw(&target);
                }
            }
            return Err(error);
        }
    }

    let manifest = format_manifest(chunks.len(), secret.len());
    if let Err(error) = write_raw(&mut primary, &manifest) {
        for cleanup_idx in old_chunk_count..chunks.len() {
            if let Ok(target) = chunk_target(name, cleanup_idx) {
                let _ = delete_raw(&target);
            }
        }
        return Err(error);
    }

    for stale_idx in chunks.len()..old_chunk_count {
        if let Ok(chunk_name) = chunk_target(name, stale_idx) {
            let _ = delete_raw(&chunk_name);
        }
    }

    Ok(())
}

pub fn read(name: &str) -> Result<Option<Vec<u8>>> {
    let primary = target(name)?;
    let Some(bytes) = read_raw(&primary)? else {
        return Ok(None);
    };
    if !bytes.starts_with(CHUNK_MANIFEST_PREFIX) {
        return Ok(Some(bytes));
    }
    let Some((chunk_count, total_len)) = parse_manifest(&bytes) else {
        return Err(Error::from_hresult(ERROR_INVALID_DATA.to_hresult()));
    };

    let mut combined = Vec::with_capacity(total_len);
    for idx in 0..chunk_count {
        let chunk_name = chunk_target(name, idx)?;
        let Some(mut chunk) = read_raw(&chunk_name)? else {
            combined.fill(0);
            return Err(Error::from_hresult(ERROR_INVALID_DATA.to_hresult()));
        };
        combined.extend_from_slice(&chunk);
        chunk.fill(0);
    }
    if combined.len() != total_len {
        combined.fill(0);
        return Err(Error::from_hresult(ERROR_INVALID_DATA.to_hresult()));
    }
    Ok(Some(combined))
}

pub fn delete(name: &str) -> Result<()> {
    let primary = target(name)?;
    let chunk_count = read_raw(&primary)
        .ok()
        .flatten()
        .and_then(|bytes| parse_manifest(&bytes))
        .map_or(0, |(count, _)| count);
    delete_raw(&primary)?;
    for idx in 0..chunk_count {
        if let Ok(chunk_name) = chunk_target(name, idx) {
            let _ = delete_raw(&chunk_name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试凭据 RAII 清理守卫，防止断言失败或中断后残留条目占满系统 Windows 凭据管理器。
    struct SecretGuard {
        name: String,
    }

    impl SecretGuard {
        fn new(prefix: &str) -> Self {
            Self {
                name: unique_name(prefix),
            }
        }
    }

    impl Drop for SecretGuard {
        fn drop(&mut self) {
            let _ = delete(&self.name);
            for idx in 0..8 {
                if let Ok(chunk) = chunk_target(&self.name, idx) {
                    let _ = delete_raw(&chunk);
                }
            }
        }
    }

    fn unique_name(prefix: &str) -> String {
        format!(
            "test:{prefix}:{}:{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    }

    #[test]
    fn credential_manager_round_trip() {
        let guard = SecretGuard::new("short");
        let name = guard.name.as_str();
        write(name, b"synthetic test value").unwrap();
        let stored = read(name);
        delete(name).unwrap();
        assert_eq!(
            stored.unwrap().as_deref(),
            Some(b"synthetic test value".as_slice())
        );
        assert_eq!(read(name).unwrap(), None);
    }

    #[test]
    fn credential_manager_large_secret_round_trip() {
        let guard = SecretGuard::new("large");
        let name = guard.name.as_str();
        let payload: Vec<u8> = (0..(MAX_BLOB_SIZE * 3 + 137))
            .map(|i| b'a' + (i % 26) as u8)
            .collect();
        write(name, &payload).unwrap();
        let stored = read(name).unwrap();
        assert_eq!(stored.as_deref(), Some(payload.as_slice()));

        delete(name).unwrap();
        assert_eq!(read(name).unwrap(), None);
        for idx in 0..4 {
            assert_eq!(read_raw(&chunk_target(name, idx).unwrap()).unwrap(), None);
        }
    }

    #[test]
    fn credential_manager_overwrite_cleans_up_stale_chunks() {
        let guard = SecretGuard::new("overwrite");
        let name = guard.name.as_str();
        let large = vec![b'x'; MAX_BLOB_SIZE * 3 + 10];
        let medium = vec![b'y'; MAX_BLOB_SIZE + 42];
        let small = b"short-token";

        write(name, &large).unwrap();
        assert_eq!(read(name).unwrap().as_deref(), Some(large.as_slice()));

        write(name, &medium).unwrap();
        assert_eq!(read(name).unwrap().as_deref(), Some(medium.as_slice()));
        assert_eq!(read_raw(&chunk_target(name, 2).unwrap()).unwrap(), None);
        assert_eq!(read_raw(&chunk_target(name, 3).unwrap()).unwrap(), None);

        write(name, small).unwrap();
        assert_eq!(read(name).unwrap().as_deref(), Some(small.as_slice()));
        for idx in 0..4 {
            assert_eq!(read_raw(&chunk_target(name, idx).unwrap()).unwrap(), None);
        }

        delete(name).unwrap();
        assert_eq!(read(name).unwrap(), None);
    }

    #[test]
    fn credential_manager_manifest_prefix_literal_round_trip() {
        let guard = SecretGuard::new("prefix");
        let name = guard.name.as_str();
        let mut payload = CHUNK_MANIFEST_PREFIX.to_vec();
        payload.extend_from_slice(b"literal-value");
        write(name, &payload).unwrap();
        let stored = read(name).unwrap();
        delete(name).unwrap();
        assert_eq!(stored.as_deref(), Some(payload.as_slice()));
        assert_eq!(read(name).unwrap(), None);
    }
}
