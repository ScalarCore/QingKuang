use std::{
    ffi::c_void,
    io::{self, Read},
    ptr,
};
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(handle: *mut c_void) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

pub(crate) struct Response {
    // Fields drop in this order. The child handles must close first.
    request: Handle,
    _connection: Handle,
    _session: Handle,
    pub status: u32,
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        if size == 0 {
            return Ok(0);
        }
        let mut read = 0;
        if unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), size, &mut read) } == 0
        {
            Err(io::Error::last_os_error())
        } else {
            Ok(read as usize)
        }
    }
}

pub(crate) struct Request<'a> {
    pub agent: &'a str,
    pub method: &'a str,
    pub host: &'a str,
    pub path: &'a str,
    pub header: &'a str,
    pub body: &'a [u8],
    pub timeouts_ms: [i32; 4],
}

impl Request<'_> {
    pub fn send(self) -> io::Result<Response> {
        self.send_https(INTERNET_DEFAULT_HTTPS_PORT, true)
    }

    pub fn send_https(self, port: u16, allow_redirects: bool) -> io::Result<Response> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let (agent, method, host, path, header) = (
            wide(self.agent),
            wide(self.method),
            wide(self.host),
            wide(self.path),
            wide(self.header),
        );
        let size = |n| u32::try_from(n).map_err(|_| io::ErrorKind::InvalidInput);
        let header_len = size(header.len() - 1)?;
        let body_len = size(self.body.len())?;
        let header_ptr = if header_len == 0 {
            ptr::null()
        } else {
            header.as_ptr()
        };
        let body_ptr = if body_len == 0 {
            ptr::null()
        } else {
            self.body.as_ptr().cast()
        };
        // All arguments are NUL-terminated strings or live buffers with explicit
        // lengths. WinHTTP calls are synchronous and the handles stay owned.
        unsafe {
            let open = |access| {
                Handle::new(WinHttpOpen(
                    agent.as_ptr(),
                    access,
                    ptr::null(),
                    ptr::null(),
                    0,
                ))
            };
            let session = open(WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY)
                .or_else(|_| open(WINHTTP_ACCESS_TYPE_DEFAULT_PROXY))?;
            let [resolve, connect, send, receive] = self.timeouts_ms;
            WinHttpSetTimeouts(session.0, resolve, connect, send, receive);
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                method.as_ptr(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            if !allow_redirects
                && WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    (&policy as *const u32).cast(),
                    4,
                ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if WinHttpSendRequest(
                request.0, header_ptr, header_len, body_ptr, body_len, body_len, 0,
            ) == 0
                || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let (mut status, mut len) = (0u32, 4u32);
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(Response {
                request,
                _connection: connection,
                _session: session,
                status,
            })
        }
    }
}
