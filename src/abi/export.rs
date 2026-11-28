// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The macro that turns `Adapter` implementations into a loadable plugin.

/// Generates the `extern "C"` symbols the engine resolves, for one or more algorithms.
///
/// This is the whole of the FFI an author writes. Invoke it **once** at the crate root of a
/// `cdylib`, naming every algorithm the library publishes:
///
/// ```ignore
/// neurotrader_sdk::export_algorithms!(MeanReversion, Breakout);
/// ```
///
/// Each named type must offer `definition() -> Definition` and `new(Option<Value>) -> Self`, which
/// is the shape every algorithm already has, and must implement
/// [`Adapter`](crate::quant::algorithm::Adapter).
///
/// # One library, several algorithms
///
/// The manifest is a list and the host walks it, registering the entries one at a time. An
/// instance names which algorithm it wants by
/// [`AlgorithmId`](crate::quant::algorithm::AlgorithmId) — the author-chosen, durable name — rather
/// than by a position in that list, so reordering this invocation changes nothing.
///
/// # The library's name
///
/// The manifest also carries the library's own name, read from `CARGO_PKG_NAME` where this macro
/// is expanded: the plugin's package name. The host files the library under that name and refuses
/// a second one with the same name unless told to replace it, so renaming the package is what
/// makes a plugin a different plugin to the host, and rebuilding it under the same name is what
/// makes it an update.
///
/// # What it does that is not obvious
///
/// Every generated symbol runs its body inside the unwind barrier, because unwinding across
/// `extern "C"` is undefined behaviour. A plugin built with `panic = "abort"` has nothing to catch
/// and will take the engine down with it; nothing here can detect that, so do not set it.
///
/// # What the library must not do
///
/// The host may unload a library while the engine runs: when the author uploads a new build, asks
/// for a reload, or removes it. It does so only once no instance of it is alive, so nothing the
/// host handed out can dangle. What the host cannot see is anything the library started on its own.
/// **A plugin must not spawn threads, register timers, or install hooks that outlive the call that
/// created them**: code that is still scheduled when the library is unmapped faults, and nothing in
/// this macro or in the manifest can detect that it was started. Everything an algorithm needs runs
/// inside the methods the host calls, on the host's thread, for the duration of the call.
///
/// The crate must be built as a `cdylib`:
///
/// ```toml
/// [lib]
/// crate-type = ["cdylib"]
/// ```
#[macro_export]
macro_rules! export_algorithms {
    ($($algorithm:ty),+ $(,)?) => {
        /// The waist this library was built against. The host reads this before it trusts anything
        /// else here, and refuses a mismatch outright.
        #[unsafe(no_mangle)]
        pub extern "C" fn nt_abi_version() -> u32 {
            $crate::abi::ABI_VERSION
        }

        /// This library's name and every algorithm it publishes, as one JSON document.
        ///
        /// The name is the package name of the crate this macro is expanded in, which is the
        /// plugin's own `Cargo.toml` because the macro is invoked at its crate root.
        ///
        /// # Safety
        ///
        /// `out` must be valid for `capacity` bytes and `out_len` must be a valid pointer.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_manifest(out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
            let algorithms = ::std::vec![$(<$algorithm>::definition()),+];
            unsafe { $crate::abi::plugin::manifest(::core::env!("CARGO_PKG_NAME"), algorithms, out, capacity, out_len) }
        }

        /// Constructs one instance of the algorithm `id` names.
        ///
        /// # Safety
        ///
        /// `id` must be valid for 16 bytes, `params` for `params_len` bytes or null when that is
        /// zero, and `out_handle` must be a valid pointer.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_instance_new(
            id: *const u8,
            params: *const u8,
            params_len: usize,
            seed: u64,
            out_handle: *mut u64,
        ) -> i32 {
            $crate::abi::plugin::guard(|| {
                if out_handle.is_null() {
                    return $crate::abi::Status::InvalidInput.as_raw();
                }
                let wanted = match unsafe { $crate::abi::plugin::read_id(id) } {
                    Ok(id) => id,
                    Err(status) => return status.as_raw(),
                };
                let parameters = match unsafe { $crate::abi::plugin::read_params(params, params_len) } {
                    Ok(parameters) => parameters,
                    Err(status) => return status.as_raw(),
                };

                $(
                    if <$algorithm>::definition().id == wanted {
                        let adapter: ::std::boxed::Box<dyn $crate::quant::algorithm::Adapter> =
                            ::std::boxed::Box::new(<$algorithm>::new(parameters));
                        let handle = $crate::abi::plugin::install(adapter, seed);
                        unsafe { *out_handle = handle };
                        return $crate::abi::Status::Ok.as_raw();
                    }
                )+

                $crate::abi::Status::UnknownAlgorithm.as_raw()
            })
        }

        /// Calls one method on one instance.
        ///
        /// # Safety
        ///
        /// `handle` must be one `nt_instance_new` issued and `nt_instance_free` has not been given.
        /// The buffers must be valid for the lengths described, and for
        /// [`Step`](crate::abi::Method::Step) both must be 8-aligned.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_instance_call(
            handle: u64,
            method: u32,
            input: *const u8,
            input_len: usize,
            out: *mut u8,
            capacity: usize,
            out_len: *mut usize,
        ) -> i32 {
            unsafe { $crate::abi::plugin::call(handle, method, input, input_len, out, capacity, out_len) }
        }

        /// Releases one instance.
        ///
        /// # Safety
        ///
        /// As `nt_instance_call`. Giving the same handle twice is refused rather than acted on.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_instance_free(handle: u64) -> i32 {
            unsafe { $crate::abi::plugin::free(handle) }
        }

        /// Installs the host's log sink, so that this library's `tracing` events reach the engine's
        /// subscriber rather than the unconfigured one a dynamic library gets by default.
        ///
        /// # Safety
        ///
        /// `sink` must be callable for as long as this library is loaded. It is: the sink is host
        /// code, and the host outlives every library it loads.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_set_log_sink(sink: $crate::abi::log_sink::NtLogFn) -> i32 {
            $crate::abi::log_sink::install(sink)
        }
    };
}
