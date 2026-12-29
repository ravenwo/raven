use std::{ffi::c_void, ptr, slice, sync::OnceLock};

use raven_hook::x86;

#[repr(C)]
struct RawVec {
    cap: usize,
    ptr: *mut u8,
    len: usize,
}

type SerializeFn = unsafe extern "C" fn(*const u8, *mut *mut RawVec) -> *mut c_void;

static WRITER: OnceLock<(SerializeFn, usize)> = OnceLock::new();

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::get("message::message_writer", || {
        raven_sigs::locate::message::message_writer(ix)
    }) {
        Ok(found) => {
            let _ = WRITER.set(unsafe {
                (
                    std::mem::transmute::<usize, SerializeFn>(found.serialize),
                    found.message_id,
                )
            });
            log::info!("message json: {found:x?}");
        }
        Err(err) => log::warn!("message json: {err}, message actions read the cache"),
    }
}

pub unsafe fn json(message: *const u8, id: u64) -> Option<String> {
    let &(serialize, id_at) = WRITER.get()?;
    let (_, Some(dealloc)) = crate::discord::host_allocator() else {
        return None;
    };
    let held = x86::read_memory(message.addr() + id_at, 8)?;
    if held.as_slice() != id.to_le_bytes() {
        return None;
    }
    let mut out = RawVec {
        cap: 0,
        ptr: ptr::dangling_mut(),
        len: 0,
    };
    let mut serializer = &raw mut out;
    let error = unsafe { serialize(message, &raw mut serializer) };
    let json = (error.is_null() && out.len <= out.cap)
        .then(|| unsafe { slice::from_raw_parts(out.ptr, out.len) })
        .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok());
    if out.cap > 0 {
        unsafe { dealloc(out.ptr, out.cap, 1) };
    }
    json.filter(|json| json.starts_with(&format!("{{\"id\":\"{id}\"")))
}
