use super::{Feed, Stitch, BLOCK_ROWS};
use std::{
    alloc::{alloc, Layout},
    ptr, slice,
};

// The C++ owner is noncopyable. The UI thread owns all calls and uses row
// pointers only until the next feed or destruction.
#[no_mangle]
extern "C" fn qk_stitch_create() -> *mut Stitch {
    // SAFETY: Layout is the exact layout later freed by Box::from_raw.
    unsafe {
        let state = alloc(Layout::new::<Stitch>()).cast::<Stitch>();
        if !state.is_null() {
            state.write(Stitch::default());
        }
        state
    }
}

#[no_mangle]
unsafe extern "C" fn qk_stitch_destroy(state: *mut Stitch) {
    if !state.is_null() {
        // SAFETY: The C++ owner transfers its unique handle back on destruction.
        drop(unsafe { Box::from_raw(state) });
    }
}

#[no_mangle]
unsafe extern "C" fn qk_stitch_width(state: *const Stitch) -> i32 {
    unsafe { state.as_ref() }.map_or(0, |state| state.width() as i32)
}

#[no_mangle]
unsafe extern "C" fn qk_stitch_height(state: *const Stitch) -> i32 {
    unsafe { state.as_ref() }.map_or(0, |state| state.height() as i32)
}

#[no_mangle]
unsafe extern "C" fn qk_stitch_row(state: *const Stitch, y: i32) -> *const u32 {
    let Some(state) = (unsafe { state.as_ref() }) else {
        return ptr::null();
    };
    let y = y as usize;
    if y >= state.height() {
        return ptr::null();
    }
    // Derive the pointer from the full block, which GDI may read in one call.
    unsafe {
        state.blocks[y / BLOCK_ROWS]
            .as_ptr()
            .add(y % BLOCK_ROWS * state.width())
    }
}

#[no_mangle]
unsafe extern "C" fn qk_stitch_feed(
    state: *mut Stitch,
    pixels: *const u32,
    w: i32,
    h: i32,
) -> Feed {
    if pixels.is_null() || w < 0 || h < 0 {
        return Feed::Unmatched;
    }
    let Some(state) = (unsafe { state.as_mut() }) else {
        return Feed::Limit;
    };
    let (w, h) = (w as usize, h as usize);
    match state.check_dimensions(w, h) {
        // SAFETY: The C++ caller owns w*h initialized pixels for the
        // duration of the call. Invalid dimensions are rejected first.
        Ok(len) => state.feed(unsafe { slice::from_raw_parts(pixels, len) }, w, h),
        Err(result) => result,
    }
}
