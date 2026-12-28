//! Light interface colours. Keep the user's annotation inks and captured pixels separate.
pub(crate) const ACCENT: u32 = 0x245be5;
pub(crate) const INK: u32 = 0x192338;
pub(crate) const MUTED: u32 = 0x5f6d82;
pub(crate) const LINE: u32 = 0xd8dfeb;
pub(crate) const SURFACE: u32 = 0xf4f7fb;
pub(crate) const SELECTED: u32 = 0xe9efff;

/// GDI uses a COLORREF, while GDI+ uses ARGB.
pub(crate) const fn rgb(value: u32) -> u32 {
    value.swap_bytes() >> 8
}
pub(crate) const fn opaque(value: u32) -> u32 {
    0xff00_0000 | value
}
