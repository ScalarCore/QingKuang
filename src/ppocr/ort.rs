use ort_sys::*;
use std::{
    ffi::{CStr, CString},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{self, NonNull},
    slice,
    sync::OnceLock,
};
use windows_sys::Win32::{
    Foundation::FreeLibrary,
    System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH},
};

struct Handle<T> {
    raw: NonNull<T>,
    release: unsafe extern "system" fn(*mut T),
}

impl<T> Handle<T> {
    fn ptr(&self) -> *mut T {
        self.raw.as_ptr()
    }
}
impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        unsafe {
            (self.release)(self.ptr());
        }
    }
}

fn check(api: &OrtApi, status: OrtStatusPtr) -> Option<()> {
    if status.0.is_null() {
        Some(())
    } else {
        unsafe {
            (api.ReleaseStatus)(status.0);
        }
        None
    }
}

fn resource<T>(
    api: &OrtApi,
    release: unsafe extern "system" fn(*mut T),
    create: impl FnOnce(*mut *mut T) -> OrtStatusPtr,
) -> Option<Handle<T>> {
    let mut raw = ptr::null_mut();
    let status = create(&mut raw);
    let owned = NonNull::new(raw).map(|raw| Handle { raw, release });
    check(api, status)?;
    owned
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn api(path: &Path) -> Option<&'static OrtApi> {
    static API: OnceLock<&OrtApi> = OnceLock::new();
    if let Some(api) = API.get() {
        return Some(api);
    }
    unsafe {
        let dll = LoadLibraryExW(
            wide(path).as_ptr(),
            ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        );
        if dll.is_null() {
            return None;
        }
        let lookup = || {
            let proc = GetProcAddress(dll, c"OrtGetApiBase".as_ptr().cast())?;
            let get = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn() -> *const OrtApiBase,
            >(proc);
            let base = get().as_ref()?;
            (base.GetApi)(ORT_API_VERSION).as_ref()
        };
        let Some(api) = lookup() else {
            FreeLibrary(dll);
            return None;
        };
        // Keep the selected runtime loaded for the life of the process.
        if API.set(api).is_err() {
            FreeLibrary(dll);
        }
        API.get().copied()
    }
}

pub(super) struct Session {
    handle: Handle<OrtSession>,
    input: CString,
    output: CString,
}

pub(super) struct Runtime {
    pub detect: Session,
    pub recognize: Session,
    memory: Handle<OrtMemoryInfo>,
    _env: Handle<OrtEnv>,
    api: &'static OrtApi,
}

// Both sessions use the CPU provider. ONNX Runtime permits concurrent Run
// calls on a session; inputs, outputs and run state are owned by each call.
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

impl Runtime {
    pub fn load(dir: &Path, threads: i32) -> Option<Self> {
        let api = api(&dir.join("onnxruntime.dll"))?;
        unsafe {
            let env = resource(api, api.ReleaseEnv, |out| {
                (api.CreateEnv)(
                    OrtLoggingLevel::ORT_LOGGING_LEVEL_ERROR,
                    c"QingKuang".as_ptr(),
                    out,
                )
            })?;
            let session = |model: &str, threads| {
                let options = resource(api, api.ReleaseSessionOptions, |out| {
                    (api.CreateSessionOptions)(out)
                })?;
                check(api, (api.SetIntraOpNumThreads)(options.ptr(), threads))?;
                // The arena keeps every tensor buffer of the largest run while the
                // engine stays warm: over 1 GB after a 4K recognition. Without it
                // that memory is returned right away, for about 4% more time.
                check(api, (api.DisableCpuMemArena)(options.ptr()))?;
                // Idle detection threads would otherwise keep the fast cores busy.
                check(
                    api,
                    (api.AddSessionConfigEntry)(
                        options.ptr(),
                        c"session.intra_op.allow_spinning".as_ptr(),
                        c"0".as_ptr(),
                    ),
                )?;
                check(
                    api,
                    (api.SetSessionGraphOptimizationLevel)(
                        options.ptr(),
                        GraphOptimizationLevel::ORT_ENABLE_ALL,
                    ),
                )?;
                let path = wide(&dir.join(model));
                let handle = resource(api, api.ReleaseSession, |out| {
                    (api.CreateSession)(env.ptr(), path.as_ptr(), options.ptr(), out)
                })?;
                let mut allocator = ptr::null_mut();
                check(api, (api.GetAllocatorWithDefaultOptions)(&mut allocator))?;
                if allocator.is_null() {
                    return None;
                }
                let name = |get: unsafe extern "system" fn(
                    *const OrtSession,
                    usize,
                    *mut OrtAllocator,
                    *mut *mut std::ffi::c_char,
                ) -> OrtStatusPtr| {
                    let mut raw = ptr::null_mut();
                    check(api, get(handle.ptr(), 0, allocator, &mut raw))?;
                    if raw.is_null() {
                        return None;
                    }
                    let result = CStr::from_ptr(raw).to_owned();
                    check(api, (api.AllocatorFree)(allocator, raw.cast()))?;
                    Some(result)
                };
                let input = name(api.SessionGetInputName)?;
                let output = name(api.SessionGetOutputName)?;
                Some(Session {
                    handle,
                    input,
                    output,
                })
            };
            let detect = session("det.onnx", threads)?;
            let recognize = session("rec.onnx", 1)?;
            let memory = resource(api, api.ReleaseMemoryInfo, |out| {
                (api.CreateCpuMemoryInfo)(
                    OrtAllocatorType::OrtArenaAllocator,
                    OrtMemType::OrtMemTypeDefault,
                    out,
                )
            })?;
            Some(Self {
                detect,
                recognize,
                memory,
                _env: env,
                api,
            })
        }
    }

    pub fn run(&self, session: &Session, input: &mut [f32], shape: [i64; 4]) -> Option<Tensor> {
        let api = self.api;
        unsafe {
            let value = resource(api, api.ReleaseValue, |out| {
                (api.CreateTensorWithDataAsOrtValue)(
                    self.memory.ptr(),
                    input.as_mut_ptr().cast(),
                    std::mem::size_of_val(input),
                    shape.as_ptr(),
                    shape.len(),
                    ONNXTensorElementDataType::ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,
                    out,
                )
            })?;
            let output = resource(api, api.ReleaseValue, |out| {
                (api.Run)(
                    session.handle.ptr(),
                    ptr::null(),
                    &session.input.as_ptr(),
                    &(value.ptr() as *const OrtValue),
                    1,
                    &session.output.as_ptr(),
                    1,
                    out,
                )
            })?;
            let info = resource(api, api.ReleaseTensorTypeAndShapeInfo, |out| {
                (api.GetTensorTypeAndShape)(output.ptr(), out)
            })?;
            let (mut dims, mut count) = (0, 0);
            check(api, (api.GetDimensionsCount)(info.ptr(), &mut dims))?;
            check(
                api,
                (api.GetTensorShapeElementCount)(info.ptr(), &mut count),
            )?;
            let mut dtype = ONNXTensorElementDataType::ONNX_TENSOR_ELEMENT_DATA_TYPE_UNDEFINED;
            check(api, (api.GetTensorElementType)(info.ptr(), &mut dtype))?;
            if dtype != ONNXTensorElementDataType::ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT
                || dims > 8
                || count.checked_mul(size_of::<f32>())? > isize::MAX as usize
            {
                return None;
            }
            let mut shape = vec![0; dims];
            check(
                api,
                (api.GetDimensions)(info.ptr(), shape.as_mut_ptr(), dims),
            )?;
            let mut data = ptr::null_mut();
            check(api, (api.GetTensorMutableData)(output.ptr(), &mut data))?;
            let data = if count == 0 {
                NonNull::dangling()
            } else {
                NonNull::new(data.cast())?
            };
            Some(Tensor {
                _owner: output,
                shape,
                data,
                count,
            })
        }
    }
}

pub(super) struct Tensor {
    _owner: Handle<OrtValue>,
    pub shape: Vec<i64>,
    data: NonNull<f32>,
    count: usize,
}
impl Tensor {
    pub fn data(&self) -> &[f32] {
        unsafe { slice::from_raw_parts(self.data.as_ptr(), self.count) }
    }
}
