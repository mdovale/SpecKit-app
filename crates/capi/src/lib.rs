//! C interface to the shared host. `include/speckit_host.h` declares it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;

use speckit_host::document::{CallResult, Document};

#[repr(C)]
pub struct SpeckitBuffer {
    pub data: *mut u8,
    pub len: usize,
}

impl SpeckitBuffer {
    fn from_vec(bytes: Vec<u8>) -> Self {
        let boxed = bytes.into_boxed_slice();
        let len = boxed.len();
        if len == 0 {
            return Self {
                data: ptr::null_mut(),
                len: 0,
            };
        }
        Self {
            data: Box::into_raw(boxed).cast::<u8>(),
            len,
        }
    }
}

/// Create a document. `max_decoded_values` is 0 for no limit.
#[unsafe(no_mangle)]
pub extern "C" fn speckit_document_new(max_decoded_values: u64) -> *mut Document {
    let limit = (max_decoded_values != 0).then_some(max_decoded_values);
    Box::into_raw(Box::new(Document::new(limit)))
}

/// # Safety
/// `document` is null or came from `speckit_document_new` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn speckit_document_free(document: *mut Document) {
    if !document.is_null() {
        drop(unsafe { Box::from_raw(document) });
    }
}

/// # Safety
/// The pointers are valid for the given lengths, and no other thread uses
/// `document` during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn speckit_document_call(
    document: *mut Document,
    command: *const u8,
    command_len: usize,
    payload: *const u8,
    payload_len: usize,
    reply_json: *mut SpeckitBuffer,
    reply_payload: *mut SpeckitBuffer,
) -> i32 {
    if reply_json.is_null() || reply_payload.is_null() {
        return 2;
    }
    unsafe {
        reply_json.write(SpeckitBuffer::from_vec(Vec::new()));
        reply_payload.write(SpeckitBuffer::from_vec(Vec::new()));
    }
    if document.is_null() || command.is_null() || (payload.is_null() && payload_len != 0) {
        return 2;
    }
    let Ok(command) = std::str::from_utf8(unsafe { slice::from_raw_parts(command, command_len) })
    else {
        return 2;
    };
    let payload = if payload_len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(payload, payload_len) }
    };
    let document = unsafe { &mut *document };
    // A panic must not unwind into Swift or C#.
    let result = catch_unwind(AssertUnwindSafe(|| document.call(command, payload)))
        .unwrap_or_else(|_| CallResult::failure("internal", "the host stopped unexpectedly"));
    let status = i32::from(!result.ok);
    unsafe {
        reply_json.write(SpeckitBuffer::from_vec(result.json.into_bytes()));
        reply_payload.write(SpeckitBuffer::from_vec(result.payload));
    }
    status
}

/// # Safety
/// `buffer` came from `speckit_document_call` and is released once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn speckit_buffer_free(buffer: SpeckitBuffer) {
    if !buffer.data.is_null() {
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(buffer.data, buffer.len)) });
    }
}
