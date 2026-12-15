use std::{ptr, slice};

#[repr(C)]
pub(crate) struct Wide {
    data: *const u16,
    length: usize,
}

impl Wide {
    pub(crate) fn borrowed(text: &[u16]) -> Self {
        Self {
            data: text.as_ptr(),
            length: text.len(),
        }
    }

    pub fn owned(text: impl IntoIterator<Item = u16>) -> Self {
        let units: Box<[u16]> = text.into_iter().collect();
        let length = units.len();
        Self {
            data: Box::into_raw(units).cast(),
            length,
        }
    }

    // The C++ caller owns the memory for the duration of the call.
    pub unsafe fn read(&self) -> &[u16] {
        if self.length == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(self.data, self.length) }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn qk_free_wide(text: Wide) {
    if !text.data.is_null() {
        // The exact pointer and length from Wide::owned are returned once.
        let owned = ptr::slice_from_raw_parts_mut(text.data.cast_mut(), text.length);
        drop(unsafe { Box::from_raw(owned) });
    }
}
