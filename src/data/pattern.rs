use super::Decoded;
use crate::model::Value;
use std::{ffi::CString, mem::MaybeUninit};

pub(super) fn captures(input: &str, pattern: &str) -> Decoded {
    let text = CString::new(input).map_err(|_| "regex input contains NUL")?;
    let expression = CString::new(pattern).map_err(|_| "regex pattern contains NUL")?;
    let mut matches = vec![
        libc::regmatch_t {
            rm_so: -1,
            rm_eo: -1
        };
        groups(pattern) + 1
    ];
    let mut regex = MaybeUninit::<libc::regex_t>::uninit();
    let status = unsafe {
        if libc::regcomp(regex.as_mut_ptr(), expression.as_ptr(), libc::REG_EXTENDED) != 0 {
            return Err(format!("invalid regex pattern: {pattern}"));
        }
        let status = libc::regexec(
            regex.as_ptr(),
            text.as_ptr(),
            matches.len(),
            matches.as_mut_ptr(),
            0,
        );
        libc::regfree(regex.as_mut_ptr());
        status
    };
    match status {
        libc::REG_NOMATCH => return Ok(Value::List(Vec::new())),
        0 => {}
        _ => return Err("regex matching failed".into()),
    }
    let mut items = Vec::with_capacity(matches.len());
    for m in matches {
        let part = if m.rm_so == -1 {
            ""
        } else {
            input
                .get(m.rm_so as usize..m.rm_eo as usize)
                .ok_or("regex capture splits a UTF-8 character")?
        };
        items.push(Value::Text(part.into()));
    }
    Ok(Value::List(items))
}

fn groups(pattern: &str) -> usize {
    let mut count = 0;
    let mut bytes = pattern.bytes().peekable();
    while let Some(c) = bytes.next() {
        match c {
            b'\\' => {
                bytes.next();
            }
            b'(' => count += 1,
            b'[' => {
                bytes.next_if_eq(&b'^');
                bytes.next_if_eq(&b']');
                while let Some(ch) = bytes.next() {
                    if ch == b']' {
                        break;
                    }
                    if ch == b'['
                        && let Some(delimiter) = bytes.next_if(|b| matches!(*b, b'.' | b':' | b'='))
                    {
                        while let Some(inner) = bytes.next() {
                            if inner == delimiter && bytes.next_if_eq(&b']').is_some() {
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    count
}
