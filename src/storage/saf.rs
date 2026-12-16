//! SAF storage target (Android): a folder the user picked through the
//! system Storage Access Framework picker.
//!
//! Every file operation goes through the small Java helper compiled into
//! the APK (`Safer` in `android/java/…`), which wraps `DocumentsContract` /
//! `ContentResolver`; this module drives it over JNI. The picked tree URI
//! and its persistable permission are held by the Java side (which also
//! persists the URI across restarts), so the app needs no storage
//! permission at all — the picker grant is what authorizes the access.
//!
//! Class lookup over JNI: `FindClass` resolves a class through the
//! *current thread's* context class loader. The `android_main` thread gets
//! one from the android-activity crate, but threads we attach ourselves
//! (sync workers, the blocking pool) do not — so [`java_init`] caches the
//! application `ClassLoader` (taken from the Activity, as a process-wide
//! global reference) and [`ensure_context_class_loader`] installs it on
//! every thread that touches the Java side, once per thread.

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};
use std::task::{Context, Poll};

use jni::objects::{JObject, JString};
use jni::refs::Reference;
use jni::signature::RuntimeMethodSignature;
use jni::strings::JNIString;
use jni::{JValue, JValueOwned};
use tokio::io::AsyncWrite;

use super::{CreateFuture, FileSystem, TargetWriter};

/// The Java helper class (package `com.ruddo.nextcloudalbumsync`).
const SAFER: &str = "com/ruddo/nextcloudalbumsync/Safer";

/// The application `ClassLoader` as a leaked JNI global reference (raw
/// pointer). Resolved once at startup from the Activity (see [`java_init`]);
/// the loader lives as long as the process, so the pointer never dangles.
static APP_CLASS_LOADER: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

thread_local! {
    /// Whether the current thread's context class loader is set up.
    static CL_SET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Raw `JavaVM` pointer as a `Send`-able wrapper: the pointer is the
/// process-wide JVM (valid until the process ends) and every JNI use goes
/// through per-call thread attachment, so crossing thread boundaries is
/// safe — the wrapper exists only to satisfy `Send` bounds (a raw pointer
/// is not `Send` itself).
#[derive(Clone, Copy)]
struct VmPtr(*mut std::ffi::c_void);

// SAFETY: see [`VmPtr`].
unsafe impl Send for VmPtr {}

/// Runs `f` and, on error, logs + clears any pending Java exception so the
/// process stays usable (`exception_describe` prints the trace to stderr /
/// logcat).
fn run_clean<T>(
    env: &mut jni::Env,
    f: impl FnOnce(&mut jni::Env) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    match f(env) {
        Ok(value) => Ok(value),
        Err(e) => {
            if env.exception_check() {
                env.exception_describe();
                env.exception_clear();
            }
            Err(e)
        }
    }
}

/// Attaches the current thread (permanently — repeated calls on the same
/// thread are a cheap thread-local check), makes the app's own classes
/// findable on it, and runs `f`.
fn with_jni<T>(
    vm: VmPtr,
    f: impl FnOnce(&mut jni::Env) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    let vm = unsafe { jni::JavaVM::from_raw(vm.0.cast()) };
    vm.attach_current_thread(|env| {
        ensure_context_class_loader(env)?;
        run_clean(env, f)
    })
}

/// Installs the application class loader as the current thread's context
/// class loader (once per thread), so `find_class` can resolve the app's
/// own classes. A loader the thread already has (android-activity installs
/// one on the UI thread) is kept.
fn ensure_context_class_loader(env: &mut jni::Env) -> jni::errors::Result<()> {
    if CL_SET.with(|c| c.get()) {
        return Ok(());
    }
    // java/lang/Thread is a boot class — findable without a context loader.
    let thread_cls = env.find_class(JNIString::new("java/lang/Thread"))?;
    let rms = RuntimeMethodSignature::from_str("()Ljava/lang/Thread;")?;
    let sig = rms.method_signature();
    let thread = env
        .call_static_method(thread_cls, JNIString::new("currentThread"), &sig, &[])?
        .l()?;

    let rms = RuntimeMethodSignature::from_str("()Ljava/lang/ClassLoader;")?;
    let sig = rms.method_signature();
    let existing = env
        .call_method(&thread, JNIString::new("getContextClassLoader"), &sig, &[])?
        .l()?;
    if !existing.is_null() {
        CL_SET.with(|c| c.set(true));
        return Ok(());
    }

    let raw = APP_CLASS_LOADER.load(SeqCst);
    if raw.is_null() {
        return Err(jni::errors::Error::NullPtr(
            "app class loader not initialised — java_init must run first",
        ));
    }
    // SAFETY: the raw pointer is a leaked JNI global reference to the
    // application ClassLoader — valid until the process ends; JObject is a
    // transparent wrapper with no Drop side effects, so viewing it this way
    // never deletes the reference.
    let loader = unsafe { JObject::from_raw(env, raw as jni::sys::jobject) };
    let rms = RuntimeMethodSignature::from_str("(Ljava/lang/ClassLoader;)V")?;
    let sig = rms.method_signature();
    env.call_method(
        &thread,
        JNIString::new("setContextClassLoader"),
        &sig,
        &[JValue::Object(&loader)],
    )?;
    CL_SET.with(|c| c.set(true));
    Ok(())
}

/// One-time Java-side init at app start (UI thread, while the Activity is
/// live): cache the application ClassLoader process-wide and hand the
/// context to `Safer.init` (which loads the persisted tree URI).
pub(crate) fn java_init(
    vm: *mut std::ffi::c_void,
    activity: *mut std::ffi::c_void,
) -> jni::errors::Result<()> {
    let vm = unsafe { jni::JavaVM::from_raw(vm.cast()) };
    vm.attach_current_thread(|env| {
        run_clean(env, |env| {
            // SAFETY: the pointer is this process's live Activity object —
            // an *unowned* JNI global reference (AndroidApp::activity_as_ptr).
            // JObject is a transparent wrapper with no Drop side effects,
            // so viewing it this way never deletes the reference.
            let act = unsafe { JObject::from_raw(env, activity as jni::sys::jobject) };

            if APP_CLASS_LOADER.load(SeqCst).is_null() {
                let rms = RuntimeMethodSignature::from_str("()Ljava/lang/ClassLoader;")?;
                let sig = rms.method_signature();
                let loader = env
                    .call_method(&act, JNIString::new("getClassLoader"), &sig, &[])?
                    .l()?;
                let global = env.new_global_ref(loader)?;
                // Leak deliberately: the static owns it for the process life.
                let raw = global.into_raw();
                APP_CLASS_LOADER.store(raw as *mut std::ffi::c_void, SeqCst);
            }

            ensure_context_class_loader(env)?;

            // Safer.init(Context): caches the context + loads the saved tree.
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str("(Landroid/content/Context;)V")?;
            let sig = rms.method_signature();
            env.call_static_method(
                cls,
                JNIString::new("init"),
                &sig,
                &[JValue::Object(&act)],
            )?;
            Ok(())
        })
    })
}

/// Opens the system SAF folder picker (the transparent `PickerActivity`).
pub(crate) fn launch_picker(
    vm: *mut std::ffi::c_void,
    activity: *mut std::ffi::c_void,
) -> jni::errors::Result<()> {
    with_jni(VmPtr(vm), |env| {
        // SAFETY: see [`java_init`].
        let act = unsafe { JObject::from_raw(env, activity as jni::sys::jobject) };
        let cls = env.find_class(JNIString::new(SAFER))?;
        let rms = RuntimeMethodSignature::from_str("(Landroid/app/Activity;)V")?;
        let sig = rms.method_signature();
        env.call_static_method(
            cls,
            JNIString::new("launchPicker"),
            &sig,
            &[JValue::Object(&act)],
        )?;
        Ok(())
    })
}

/// The persisted tree URI; `None` when nothing was picked yet.
pub(crate) fn saved_tree(vm: *mut std::ffi::c_void) -> jni::errors::Result<Option<String>> {
    with_jni(VmPtr(vm), |env| {
        let cls = env.find_class(JNIString::new(SAFER))?;
        let rms = RuntimeMethodSignature::from_str("()Ljava/lang/String;")?;
        let sig = rms.method_signature();
        let out = env.call_static_method(cls, JNIString::new("savedTree"), &sig, &[])?;
        jvalue_to_opt_string(env, out)
    })
}

/// Reads a `java.lang.String` (null → "") out of a method result.
fn jvalue_to_string(env: &mut jni::Env, val: JValueOwned) -> jni::errors::Result<String> {
    let obj = match val.l() {
        Ok(obj) => obj,
        // A null java.lang.String return arrives as an error or as a null
        // object — both mean "empty".
        Err(_) => return Ok(String::new()),
    };
    if obj.is_null() {
        return Ok(String::new());
    }
    // SAFETY: the called method is declared to return java.lang.String; the
    // object *is* a JString, only viewed through the raw reference.
    let jstr: JString = unsafe { <JString as Reference>::kind_from_raw(obj.as_raw()) };
    jstr.try_to_string(env)
}

/// Like [`jvalue_to_string`], but an empty string means "no value".
fn jvalue_to_opt_string(
    env: &mut jni::Env,
    val: JValueOwned,
) -> jni::errors::Result<Option<String>> {
    let s = jvalue_to_string(env, val)?;
    Ok(if s.is_empty() { None } else { Some(s) })
}

/// A sync target rooted at the user's picked SAF tree.
///
/// Holds the process-wide `JavaVM` pointer; every call goes through
/// [`with_jni`], which attaches the calling thread and ensures the app's
/// classes are resolvable on it. The Java helper is synchronized, so the
/// type can be shared across the sync workers.
pub struct SafFileSystem {
    vm: *mut std::ffi::c_void,
}

// SAFETY: `vm` is the process-wide JavaVM (valid until the process ends);
// all JNI use goes through per-call thread attachment (no JNI state is
// held in this type) and the Java side is synchronized — so it can be
// sent to *and shared by* (`Sync`) the sync workers.
unsafe impl Send for SafFileSystem {}
unsafe impl Sync for SafFileSystem {}

impl SafFileSystem {
    pub fn new(vm: *mut std::ffi::c_void) -> Self {
        Self { vm }
    }

    /// Calls a static void `Safer` method taking `java.lang.String` args.
    fn void_call(&self, method: &str, sig: &str, args: &[&str]) -> Result<(), String> {
        with_jni(VmPtr(self.vm), |env| {
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str(sig)?;
            let msig = rms.method_signature();
            // The java.lang.String objects and their JObject views must all
            // outlive the JValue borrows, so they are collected first.
            let mut strings = Vec::with_capacity(args.len());
            for a in args {
                strings.push(JString::new(env, a)?);
            }
            let mut objects = Vec::with_capacity(args.len());
            for js in &strings {
                // SAFETY: a JString *is* a java.lang.String object; the raw
                // reference views the very same object as a JObject.
                let jo: JObject = unsafe { JObject::kind_from_raw(js.as_raw()) };
                objects.push(jo);
            }
            let mut jvals = Vec::with_capacity(args.len());
            for jo in &objects {
                jvals.push(JValue::Object(jo));
            }
            env.call_static_method(cls, JNIString::new(method), &msig, &jvals)?;
            Ok(())
        })
        .map_err(|e| {
            // The Java stack trace was printed by the JNI error handling;
            // keep the process usable and surface a clean message.
            eprintln!("SAF {method} failed: {e:?}");
            format!("SAF {method} failed")
        })
    }
}

impl FileSystem for SafFileSystem {
    fn describe(&self) -> String {
        with_jni(VmPtr(self.vm), |env| {
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str("()Ljava/lang/String;")?;
            let sig = rms.method_signature();
            let out =
                env.call_static_method(cls, JNIString::new("treeName"), &sig, &[])?;
            jvalue_to_string(env, out)
        })
        .unwrap_or_default()
    }

    fn validate(&self) -> Result<(), String> {
        with_jni(VmPtr(self.vm), |env| {
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str("()Z")?;
            let sig = rms.method_signature();
            let out = env.call_static_method(
                cls,
                JNIString::new("savedTreeAccessible"),
                &sig,
                &[],
            )?;
            out.z()
        })
        .map_err(|e| {
            eprintln!("SAF validate failed: {e:?}");
            "cannot check the selected folder".to_string()
        })
        .and_then(|ok| {
            if ok {
                Ok(())
            } else {
                Err("the selected folder is no longer accessible — pick it again".to_string())
            }
        })
    }

    fn list_files(&self) -> Result<HashMap<String, u64>, String> {
        let json = with_jni(VmPtr(self.vm), |env| {
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str("()Ljava/lang/String;")?;
            let sig = rms.method_signature();
            let out = env.call_static_method(cls, JNIString::new("list"), &sig, &[])?;
            jvalue_to_string(env, out)
        })
        .map_err(|e| {
            eprintln!("SAF list failed: {e:?}");
            "cannot list the selected folder".to_string()
        })?;

        let value: serde_json::Value =
            serde_json::from_str(&json).map_err(|e| format!("bad SAF listing: {e}"))?;
        let mut files = HashMap::new();
        if let Some(items) = value.as_array() {
            for item in items {
                if let (Some(name), Some(size)) = (
                    item.get("name").and_then(serde_json::Value::as_str),
                    item.get("size").and_then(serde_json::Value::as_u64),
                ) {
                    files.insert(name.to_string(), size);
                }
            }
        }
        Ok(files)
    }

    fn create<'a>(&'a self, name: &'a str) -> CreateFuture<'a> {
        // Creating the document + opening the output stream is a provider
        // round-trip: keep it off the async runtime worker.
        let vm = VmPtr(self.vm);
        let name = name.to_string();
        Box::pin(async move {
            // The closure maps JNI errors to String: only Send types may
            // cross the spawn_blocking boundary. `name` moves into it; the
            // join-error path below uses a copy.
            let name_for_join = name.clone();
            let uri = tokio::task::spawn_blocking(move || -> Result<String, String> {
                with_jni(vm, |env| {
                    let js = JString::new(env, &name)?;
                    // SAFETY: the JString *is* the java.lang.String object;
                    // the raw reference views the very same object.
                    let jo: JObject = unsafe { JObject::kind_from_raw(js.as_raw()) };
                    let cls = env.find_class(JNIString::new(SAFER))?;
                    let rms = RuntimeMethodSignature::from_str(
                        "(Ljava/lang/String;)Ljava/lang/String;",
                    )?;
                    let sig = rms.method_signature();
                    let out = env.call_static_method(
                        cls,
                        JNIString::new("create"),
                        &sig,
                        &[JValue::Object(&jo)],
                    )?;
                    jvalue_to_string(env, out)
                })
                .map_err(|e| {
                    eprintln!("SAF create failed: {e:?}");
                    format!("cannot create {name}")
                })
            })
            .await
            .map_err(|e| format!("cannot create {name_for_join}: {e}"))??;
            Ok(Box::new(SafWriter { vm, uri, closed: false }) as TargetWriter)
        })
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        self.void_call(
            "rename",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[from, to],
        )
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        self.void_call("remove", "(Ljava/lang/String;)V", &[name])
    }
}

/// Writer for one SAF document: streams bytes into the output stream the
/// Java helper opened for the created document (`Safer.write`).
///
/// The JNI calls are synchronous: `poll_write` briefly blocks the async
/// worker for one provider write — chunks are bounded by the server's
/// stream chunks and the sync runs two workers, so this is acceptable;
/// moving them to `spawn_blocking` is future work.
pub struct SafWriter {
    vm: VmPtr,
    uri: String,
    closed: bool,
}

// Every field is `Send` (the [`VmPtr`] wrapper, `String`, `bool`), so the
// writer is automatically `Send` for the download task that owns it.

impl SafWriter {
    fn call(&self, method: &str, sig: &str, data: Option<&[u8]>) -> jni::errors::Result<()> {
        with_jni(self.vm, |env| {
            let cls = env.find_class(JNIString::new(SAFER))?;
            let rms = RuntimeMethodSignature::from_str(sig)?;
            let msig = rms.method_signature();
            let uri_js = JString::new(env, &self.uri)?;
            // SAFETY: the JString *is* the java.lang.String object; the raw
            // reference views the very same object as a JObject.
            let uri_obj: JObject = unsafe { JObject::kind_from_raw(uri_js.as_raw()) };
            // The byte array and its JObject view must outlive the call,
            // so they are bound before `jvals` borrows them.
            let arr = data
                .map(|bytes| env.byte_array_from_slice(bytes))
                .transpose()?;
            // SAFETY: the byte array *is* a java object.
            let arr_obj: Option<JObject> =
                arr.as_ref().map(|a| unsafe { JObject::kind_from_raw(a.as_raw()) });
            let mut jvals: Vec<JValue> = vec![JValue::Object(&uri_obj)];
            if let Some(obj) = arr_obj.as_ref() {
                jvals.push(JValue::Object(obj));
            }
            env.call_static_method(cls, JNIString::new(method), &msig, &jvals)?;
            Ok(())
        })
    }
}

impl AsyncWrite for SafWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.closed {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "SAF writer closed",
            )));
        }
        match this.call("write", "(Ljava/lang/String;[B)V", Some(buf)) {
            Ok(()) => Poll::Ready(Ok(buf.len())),
            Err(e) => {
                eprintln!("SAF write failed: {e:?}");
                Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!("SAF write failed: {e}"),
                )))
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // The Java side flushes on close; nothing to do per chunk.
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.closed {
            this.closed = true;
            // Best effort: if this download failed, the temp-file guard
            // removes the document anyway.
            let _ = this.call("close", "(Ljava/lang/String;)V", None);
        }
        Poll::Ready(Ok(()))
    }
}

impl Drop for SafWriter {
    fn drop(&mut self) {
        if !self.closed {
            self.closed = true;
            // Close the Java-side stream; the temp-file guard removes the
            // document itself (Safer.remove closes a still-open stream).
            let _ = self.call("close", "(Ljava/lang/String;)V", None);
        }
    }
}
