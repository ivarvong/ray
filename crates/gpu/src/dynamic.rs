//! Loading system libraries by name, so nothing has to be linked or installed
//! for a device this machine lacks.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// Never closed: functions taken from it live as long as the program.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    pub fn open(name: &str) -> Result<Library, String> {
        let c = CString::new(name).map_err(|e| e.to_string())?;
        const NOW: c_int = 2;
        let l = unsafe { dlopen(c.as_ptr(), NOW) };
        if !l.is_null() {
            return Ok(Library(l));
        }
        let why = unsafe { dlerror() };
        Err(if why.is_null() {
            format!("cannot open {name}")
        } else {
            unsafe { CStr::from_ptr(why) }.to_string_lossy().into_owned()
        })
    }
    /// # Safety
    /// `T` must be a function pointer type that matches the symbol.
    pub unsafe fn get<T: Copy>(&self, name: &str) -> Result<T, String> {
        assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
        let c = CString::new(name).map_err(|e| e.to_string())?;
        let p = dlsym(self.0, c.as_ptr());
        if p.is_null() {
            return Err(format!("{name} is missing"));
        }
        Ok(std::mem::transmute_copy(&p))
    }
}
