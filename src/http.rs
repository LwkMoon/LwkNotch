//! Minimal HTTPS GET using Windows' own WinHTTP (no extra libraries).

use windows::Win32::Networking::WinHttp::*;
use windows::core::*;

/// GET `url` (https://, http:// or webcal://) and return the body as text.
/// Errors are short, user-facing messages; a 404 is reported as "404".
pub fn get(url: &str) -> std::result::Result<String, String> {
    fetch(url, 16 << 20).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// GET `url` as bytes (up to 64 MB). Redirects (GitHub release assets) are followed.
pub fn get_bytes(url: &str) -> std::result::Result<Vec<u8>, String> {
    fetch(url, 64 << 20)
}

/// SHA-256 of `data` as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out).ok().ok()? };
    Some(out.iter().map(|b| format!("{b:02x}")).collect())
}

fn fetch(url: &str, max: usize) -> std::result::Result<Vec<u8>, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("webcal://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Links must start with https://".into());
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h, p.parse().unwrap_or(443)),
        _ => (hostport, if secure { INTERNET_DEFAULT_HTTPS_PORT } else { INTERNET_DEFAULT_HTTP_PORT }),
    };
    unsafe {
        let session = WinHttpOpen(w!("LwkNotch"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("Network unavailable".into());
        }
        let _s = Closer(session);
        let _ = WinHttpSetTimeouts(session, 5000, 5000, 10000, 20000);
        let connect = WinHttpConnect(session, &HSTRING::from(host), port, 0);
        if connect.is_null() {
            return Err(format!("Couldn't reach {host}"));
        }
        let _c = Closer(connect);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = WinHttpOpenRequest(connect, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
        if request.is_null() {
            return Err("Couldn't create the request".into());
        }
        let _r = Closer(request);
        WinHttpSendRequest(request, None, None, 0, 0, 0).map_err(|_| format!("Couldn't reach {host}"))?;
        WinHttpReceiveResponse(request, std::ptr::null_mut()).map_err(|_| format!("No response from {host}"))?;
        let mut status = 0u32;
        let mut len = 4u32;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut _ as _),
            &mut len,
            std::ptr::null_mut(),
        );
        if status == 404 {
            return Err("404".into());
        }
        if status != 200 {
            return Err(format!("{host} answered {status}"));
        }
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr() as _, avail, &mut read).is_err() || read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > max {
                return Err("Download too large".into());
            }
        }
        Ok(body)
    }
}

struct Closer(*mut core::ffi::c_void);

impl Drop for Closer {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_known_value() {
        assert_eq!(super::sha256_hex(b"abc").as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }
}
