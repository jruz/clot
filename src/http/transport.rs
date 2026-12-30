use super::{Error, Reply, Request};
use std::ffi::{CString, c_char, c_int, c_long, c_void};
use std::{ptr, slice, str, sync::OnceLock};

const URL: c_int = 10002;
const PROTOCOLS_STR: c_int = 10318;
const NOSIGNAL: c_int = 99;
const TIMEOUT_MS: c_int = 155;
const HTTPHEADER: c_int = 10023;
const HEADERFUNCTION: c_int = 20079;
const HEADERDATA: c_int = 10029;
const WRITEFUNCTION: c_int = 20011;
const WRITEDATA: c_int = 10001;
const CUSTOMREQUEST: c_int = 10036;
const POSTFIELDSIZE_LARGE: c_int = 30120;
const POSTFIELDS: c_int = 10015;
const RESPONSE_CODE: c_int = 0x200002;

type Handle = *mut c_void;
type Callback = unsafe extern "C" fn(*mut u8, usize, usize, *mut Buffer) -> usize;

#[link(name = "curl")]
unsafe extern "C" {
    fn curl_global_init(flags: c_long) -> c_int;
    fn curl_easy_init() -> Handle;
    fn curl_easy_setopt(handle: Handle, option: c_int, ...) -> c_int;
    fn curl_easy_perform(handle: Handle) -> c_int;
    fn curl_easy_getinfo(handle: Handle, info: c_int, ...) -> c_int;
    fn curl_easy_cleanup(handle: Handle);
    fn curl_slist_append(headers: Handle, line: *const c_char) -> Handle;
    fn curl_slist_free_all(headers: Handle);
}

struct Buffer {
    bytes: Vec<u8>,
    limit: usize,
    headers: bool,
}

unsafe extern "C" fn append(
    data: *mut u8,
    size: usize,
    count: usize,
    target: *mut Buffer,
) -> usize {
    if size != 1 || count == 0 {
        return 0;
    }
    let buffer = unsafe { &mut *target };
    if count > buffer.limit {
        return 0;
    }
    let bytes = unsafe { slice::from_raw_parts(data, count) };
    if buffer.headers && bytes.starts_with(b"HTTP/") {
        buffer.bytes.clear()
    }
    if count > buffer.limit - buffer.bytes.len() || buffer.bytes.try_reserve(count).is_err() {
        return 0;
    }
    buffer.bytes.extend_from_slice(bytes);
    count
}

struct Transfer {
    easy: Handle,
    headers: Handle,
}
impl Drop for Transfer {
    fn drop(&mut self) {
        unsafe {
            curl_easy_cleanup(self.easy);
            curl_slist_free_all(self.headers);
        }
    }
}

fn open(headers: &[CString]) -> Result<Transfer, Error> {
    static INIT: OnceLock<c_int> = OnceLock::new();
    check(*INIT.get_or_init(|| unsafe { curl_global_init(3) }))?;
    let easy = unsafe { curl_easy_init() };
    if easy.is_null() {
        return Err(Error::Transport);
    }
    let mut transfer = Transfer {
        easy,
        headers: ptr::null_mut(),
    };
    for header in headers {
        let list = unsafe { curl_slist_append(transfer.headers, header.as_ptr()) };
        if list.is_null() {
            return Err(Error::Invalid("cannot set HTTP header"));
        }
        transfer.headers = list;
    }
    Ok(transfer)
}

fn check(code: c_int) -> Result<(), Error> {
    if code != 0 {
        return Err(Error::Transport);
    }
    Ok(())
}

pub(super) fn send(request: &Request<'_>, url: &str, timeout_ms: u64) -> Result<Reply, Error> {
    let url = CString::new(url).map_err(|_| Error::Invalid("invalid HTTP URL"))?;
    let verb = CString::new(request.verb).map_err(|_| Error::Transport)?;
    let mut fields = Buffer {
        bytes: Vec::new(),
        limit: 256 * 1024,
        headers: true,
    };
    let mut body = Buffer {
        bytes: Vec::new(),
        limit: 16 * 1024 * 1024,
        headers: false,
    };
    let transfer = open(&request.headers)?;
    let easy = transfer.easy;
    let mut status: c_long = 0;
    unsafe {
        check(curl_easy_setopt(easy, URL, url.as_ptr()))?;
        check(curl_easy_setopt(
            easy,
            PROTOCOLS_STR,
            c"http,https".as_ptr(),
        ))?;
        check(curl_easy_setopt(easy, NOSIGNAL, 1 as c_long))?;
        check(curl_easy_setopt(easy, TIMEOUT_MS, timeout_ms as c_long))?;
        check(curl_easy_setopt(easy, HTTPHEADER, transfer.headers))?;
        check(curl_easy_setopt(easy, HEADERFUNCTION, append as Callback))?;
        check(curl_easy_setopt(easy, HEADERDATA, &raw mut fields))?;
        check(curl_easy_setopt(easy, WRITEFUNCTION, append as Callback))?;
        check(curl_easy_setopt(easy, WRITEDATA, &raw mut body))?;
        check(curl_easy_setopt(easy, CUSTOMREQUEST, verb.as_ptr()))?;
        if !request.body.is_empty() || request.verb != "GET" {
            let data = if request.body.is_empty() {
                c"".as_ptr()
            } else {
                request.body.as_ptr().cast()
            };
            check(curl_easy_setopt(
                easy,
                POSTFIELDSIZE_LARGE,
                request.body.len() as i64,
            ))?;
            check(curl_easy_setopt(easy, POSTFIELDS, data))?;
        }
        check(curl_easy_perform(easy))?;
        check(curl_easy_getinfo(easy, RESPONSE_CODE, &raw mut status))?;
    }
    drop(transfer);
    if status == 0 {
        return Err(Error::Transport);
    }
    let status = u16::try_from(status).map_err(|_| Error::Transport)?;
    let headers = str::from_utf8(&fields.bytes)
        .map_err(|_| Error::Invalid("invalid HTTP metadata encoding"))?
        .lines()
        .filter(|line| !line.starts_with("HTTP/"))
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Ok(Reply {
        status,
        headers,
        body: body.bytes,
    })
}
