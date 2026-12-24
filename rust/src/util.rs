/// Encode a Rust string as a NUL-terminated UTF-16 buffer for Win32 W APIs.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copy a string into the fixed-size UTF-16 field of a Win32 struct.
pub fn copy_wide(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let mut n = 0usize;
    for ch in text.encode_utf16() {
        if n + 1 >= dst.len() {
            break;
        }
        dst[n] = ch;
        n += 1;
    }
    dst[n] = 0;
}

pub fn format_hhmm(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}
