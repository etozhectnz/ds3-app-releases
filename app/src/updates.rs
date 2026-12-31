//! Looks for a newer version. Releases are published in a separate public
//! repository, so no token is needed.

use serde::{Deserialize, Serialize};

/// The page with the newest installer.
pub const PAGE: &str = "https://github.com/etozhectnz/ds3-app-releases/releases/latest";
#[cfg(windows)]
const HOST: &str = "api.github.com";
#[cfg(windows)]
const PATH: &str = "/repos/etozhectnz/ds3-app-releases/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Status {
    /// Not checked yet.
    #[default]
    Unknown,
    Current,
    Available(String),
    /// Nothing has been published so far.
    Unpublished,
    Failed(Failure),
}

/// Kept without words: the language may change after the search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "code", rename_all = "snake_case")]
pub enum Failure {
    /// The server answered with this code.
    Status(u32),
    /// The answer makes no sense.
    Answer,
    /// No connection, with the error code of Windows.
    #[cfg(windows)]
    Offline(i32),
    #[cfg(not(windows))]
    Unsupported,
}

/// Asks the server. Takes up to half a minute without a network.
pub fn check() -> Status {
    match latest_release() {
        Ok((200, body)) => evaluate(&body, env!("CARGO_PKG_VERSION")),
        Ok((404, _)) => Status::Unpublished,
        Ok((status, _)) => Status::Failed(Failure::Status(status)),
        Err(error) => Status::Failed(error),
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

fn evaluate(body: &[u8], own: &str) -> Status {
    let release = serde_json::from_slice::<Release>(body).ok();
    let latest = release.and_then(|release| parse_version(&release.tag_name));
    let (Some(latest), Some(own)) = (latest, parse_version(own)) else {
        return Status::Failed(Failure::Answer);
    };
    if latest > own {
        let [major, minor, patch] = latest;
        Status::Available(format!("{major}.{minor}.{patch}"))
    } else {
        Status::Current
    }
}

/// Understands `1.2.3` and `v1.2.3`.
fn parse_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = [next()?, next()?, next()?];
    parts.next().is_none().then_some(version)
}

#[cfg(not(windows))]
fn latest_release() -> Result<(u32, Vec<u8>), Failure> {
    Err(Failure::Unsupported)
}

/// Status code and body. Uses the HTTP client of Windows, which also knows the
/// proxy and the certificates of the user.
#[cfg(windows)]
fn latest_release() -> Result<(u32, Vec<u8>), Failure> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Networking::WinHttp::*;
    use windows_sys::core::{BOOL, w};

    /// Release notes are short. Anything longer is not what was asked for.
    const MAX_BODY: usize = 1024 * 1024;
    const TIMEOUT_MS: i32 = 10_000;

    struct Handle(*mut c_void);

    impl Handle {
        fn new(handle: *mut c_void) -> Result<Self, Failure> {
            if handle.is_null() {
                Err(last_error())
            } else {
                Ok(Self(handle))
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is valid and closed only here.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    fn last_error() -> Failure {
        let error = std::io::Error::last_os_error();
        Failure::Offline(error.raw_os_error().unwrap_or_default())
    }

    fn done(result: BOOL) -> Result<(), Failure> {
        if result == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (host, path) = (wide(HOST), wide(PATH));

    // SAFETY: all strings are null-terminated and all buffers outlive the calls
    // that use them; the calls are synchronous. Handles close in reverse order.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("ds3-app"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        done(WinHttpSetTimeouts(
            session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS,
        ))?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            host.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, null_mut()))?;

        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        done(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut len,
            null_mut(),
        ))?;

        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0;
            done(WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                return Ok((status, body));
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return Err(Failure::Answer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(tag: &str) -> Status {
        let body = format!(r#"{{"tag_name": "{tag}", "draft": false}}"#);
        evaluate(body.as_bytes(), "0.1.9")
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(tag("v0.1.10"), Status::Available("0.1.10".into()));
        assert_eq!(tag("1.0.0"), Status::Available("1.0.0".into()));
        assert_eq!(tag("v0.1.9"), Status::Current);
        assert_eq!(tag("v0.1.8"), Status::Current);
    }

    #[test]
    fn a_strange_answer_is_an_error() {
        for name in ["latest", "v1.2", "v1.2.3.4", "v1.2.3-beta"] {
            assert!(matches!(tag(name), Status::Failed(_)), "{name}");
        }
        assert!(matches!(evaluate(b"<html>", "0.1.9"), Status::Failed(_)));
    }
}
