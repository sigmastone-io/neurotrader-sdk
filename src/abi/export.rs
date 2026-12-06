// SPDX-FileCopyrightText: 2026 Sigmastone OÜ
// SPDX-License-Identifier: MPL-2.0

//! The macros that turn `Adapter` implementations and analysis tools into a loadable plugin.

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
        $crate::export_plugin! {
            algorithms: [$($algorithm),+],
        }
    };
}

/// Generates the `extern "C"` symbols the engine resolves, for a library that publishes analysis
/// tools, with or without algorithms.
///
/// The symbols are the ones [`export_algorithms!`](crate::export_algorithms) generates, and a crate
/// has one set of them, so a library invokes one macro or the other, once. Each section is
/// optional, and they are written in this order:
///
/// ```ignore
/// neurotrader_sdk::export_plugin! {
///     algorithms: [MeanReversion],
///     after_run: [TailRatio],
///     per_bar: [RollingBeta],
///     across_runs: [SpreadOfCandidates],
/// }
/// ```
///
/// A type under `algorithms` is what `export_algorithms!` takes. A type under one of the other three
/// must offer `definition() -> ToolDefinition` and `new() -> Self`, and must implement the trait of
/// its section: [`AfterRun`](crate::analysis::AfterRun), [`PerBar`](crate::analysis::PerBar) or
/// [`AcrossRuns`](crate::analysis::AcrossRuns). The section is written out, and not read from the
/// definition's `point`, because it decides which trait the macro asks the type for, and that is
/// settled when the plugin is compiled. A host refuses a tool whose section and `point` disagree.
///
/// `new` takes nothing. A tool's parameters and its seed reach it in the
/// [`Context`](crate::analysis::Context) of each call, because the host builds one instance and
/// uses it for every step that names the tool, whatever parameters each step has.
///
/// Everything [`export_algorithms!`](crate::export_algorithms) says about panics, threads and the
/// `cdylib` crate type holds here.
#[macro_export]
macro_rules! export_plugin {
    (
        $(algorithms: [$($algorithm:ty),* $(,)?] $(,)?)?
        $(after_run: [$($after_run:ty),* $(,)?] $(,)?)?
        $(per_bar: [$($per_bar:ty),* $(,)?] $(,)?)?
        $(across_runs: [$($across_runs:ty),* $(,)?] $(,)?)?
    ) => {
        /// The waist this library was built against. The host reads this before it trusts anything
        /// else here, and refuses a mismatch outright.
        #[unsafe(no_mangle)]
        pub extern "C" fn nt_abi_version() -> u32 {
            $crate::abi::ABI_VERSION
        }

        /// This library's name and every algorithm and tool it publishes, as one JSON document.
        ///
        /// The name is the package name of the crate this macro is expanded in, which is the
        /// plugin's own `Cargo.toml` because the macro is invoked at its crate root.
        ///
        /// # Safety
        ///
        /// `out` must be valid for `capacity` bytes and `out_len` must be a valid pointer.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nt_manifest(out: *mut u8, capacity: usize, out_len: *mut usize) -> i32 {
            let algorithms: ::std::vec::Vec<$crate::quant::algorithm::Definition> = ::std::vec![$($(<$algorithm>::definition()),*)?];
            let tools: ::std::vec::Vec<$crate::analysis::ToolDefinition> = ::std::vec![
                $($(<$after_run>::definition(),)*)?
                $($(<$per_bar>::definition(),)*)?
                $($(<$across_runs>::definition(),)*)?
            ];
            unsafe { $crate::abi::plugin::manifest_with_tools(::core::env!("CARGO_PKG_NAME"), algorithms, tools, out, capacity, out_len) }
        }

        /// Constructs one instance of the algorithm or the tool `id` names.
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
                let wanted = match unsafe { $crate::abi::plugin::read_raw_id(id) } {
                    Ok(id) => id,
                    Err(status) => return status.as_raw(),
                };
                let parameters = match unsafe { $crate::abi::plugin::read_params(params, params_len) } {
                    Ok(parameters) => parameters,
                    Err(status) => return status.as_raw(),
                };

                $($(
                    if $crate::abi::plugin::names_algorithm(&wanted, &<$algorithm>::definition().id) {
                        let adapter: ::std::boxed::Box<dyn $crate::quant::algorithm::Adapter> =
                            ::std::boxed::Box::new(<$algorithm>::new(parameters));
                        let handle = $crate::abi::plugin::install(adapter, seed);
                        unsafe { *out_handle = handle };
                        return $crate::abi::Status::Ok.as_raw();
                    }
                )*)?

                $($(
                    if $crate::abi::plugin::names_tool(&wanted, &<$after_run>::definition().id) {
                        let tool: ::std::boxed::Box<dyn $crate::analysis::AfterRun> = ::std::boxed::Box::new(<$after_run>::new());
                        let handle = $crate::abi::tool::install($crate::abi::tool::ToolKind::AfterRun(tool));
                        unsafe { *out_handle = handle };
                        return $crate::abi::Status::Ok.as_raw();
                    }
                )*)?

                $($(
                    if $crate::abi::plugin::names_tool(&wanted, &<$per_bar>::definition().id) {
                        let tool: ::std::boxed::Box<dyn $crate::analysis::PerBar> = ::std::boxed::Box::new(<$per_bar>::new());
                        let handle = $crate::abi::tool::install($crate::abi::tool::ToolKind::PerBar(tool));
                        unsafe { *out_handle = handle };
                        return $crate::abi::Status::Ok.as_raw();
                    }
                )*)?

                $($(
                    if $crate::abi::plugin::names_tool(&wanted, &<$across_runs>::definition().id) {
                        let tool: ::std::boxed::Box<dyn $crate::analysis::AcrossRuns> = ::std::boxed::Box::new(<$across_runs>::new());
                        let handle = $crate::abi::tool::install($crate::abi::tool::ToolKind::AcrossRuns(tool));
                        unsafe { *out_handle = handle };
                        return $crate::abi::Status::Ok.as_raw();
                    }
                )*)?

                // A library of tools alone takes neither: both reach a tool in the context of a call.
                let _ = (&parameters, seed);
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
