//! The AVFoundation backend, opened from `libspatial360_avf.dylib` the first time it is needed: linking the
//! frameworks would cost every launch memory even when ffmpeg does the work.
#![cfg(target_os = "macos")]

use std::ffi::{CString, c_char};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use spatial360_domain::{AudioIn, AudioOut, BUILD, Backend, Error, Media, Mux, Result, Sink, Source};

const LIBRARY: &str = "libspatial360_avf.dylib";

pub struct AvFoundation;

/// The library sits next to the executable, or in the app bundle's Frameworks folder.
fn candidates() -> Vec<PathBuf> {
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf())) else { return Vec::new() };
    vec![dir.join(LIBRARY), dir.join("../Frameworks").join(LIBRARY)]
}

fn backend() -> Option<&'static dyn Backend> {
    static BACKEND: OnceLock<Option<&'static dyn Backend>> = OnceLock::new();
    *BACKEND.get_or_init(|| {
        let build = CString::new(BUILD).expect("a build id has no NUL");
        candidates().into_iter().filter(|path| path.is_file()).find_map(|path| {
            // SAFETY: the library is spatial360-avf; the build check below refuses one from another build.
            let library = unsafe { libloading::Library::new(&path) }.ok()?;
            let library: &'static libloading::Library = Box::leak(Box::new(library));
            type Entry = unsafe extern "C" fn(*const c_char) -> *const &'static dyn Backend;
            let entry = unsafe { library.get::<Entry>(b"spatial360_avf_backend") }.ok()?;
            let backend = unsafe { entry(build.as_ptr()) };
            (!backend.is_null()).then(|| unsafe { *backend })
        })
    })
}

fn missing() -> Error {
    Error::Unsupported(format!("{LIBRARY} from this build not found next to the executable"))
}

impl Source for AvFoundation {
    fn supports(&self, path: &Path) -> bool {
        backend().is_some_and(|b| Source::supports(b, path))
    }

    fn probe(&self, path: &Path) -> Result<Media> {
        backend().ok_or_else(missing)?.probe(path)
    }

    fn audio(&self, path: &Path) -> Result<Box<dyn AudioIn>> {
        backend().ok_or_else(missing)?.audio(path)
    }
}

impl Sink for AvFoundation {
    fn supports(&self, mux: &Mux) -> bool {
        backend().is_some_and(|b| Sink::supports(b, mux))
    }

    fn open(&self, mux: &Mux) -> Result<Box<dyn AudioOut>> {
        backend().ok_or_else(missing)?.open(mux)
    }
}
