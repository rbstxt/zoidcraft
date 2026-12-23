use std::time::Instant;

use serde_json::Value;
use wasmi::{
    Caller, CompilationMode, Config, Engine, ExternType, Linker, StoreLimitsBuilder, TrapCode,
    ValType,
};

use crate::HostError;
use crate::block::{decode_block, encode_block};

/// Hard per-call linear memory cap from the plugin API specification.
pub const MAX_MEMORY_BYTES: usize = 256 * 1024 * 1024;
/// Hard per-call output block cap from the plugin API specification.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_FUEL: u64 = 25_000_000;
const MAX_LOG_BYTES: usize = 64 * 1024;
const MAX_LOG_MESSAGES: usize = 1024;
const MAX_TABLES: usize = 4;
const MAX_TABLE_ELEMENTS: usize = 1024 * 1024;

/// Resource budgets for one fresh plugin instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum Wasmi fuel available to `start`, `zc_alloc`, and the called function combined.
    pub fuel: u64,
    /// Maximum linear-memory bytes. Values above 256 MiB are clamped to the API hard cap.
    pub memory_bytes: usize,
    /// Maximum encoded output block bytes. Values above 64 MiB are clamped to the API hard cap.
    pub output_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            fuel: DEFAULT_FUEL,
            memory_bytes: MAX_MEMORY_BYTES,
            output_bytes: MAX_OUTPUT_BYTES,
        }
    }
}

impl Limits {
    fn memory_bytes(self) -> usize {
        self.memory_bytes.min(MAX_MEMORY_BYTES)
    }

    fn output_bytes(self) -> usize {
        self.output_bytes.min(MAX_OUTPUT_BYTES)
    }
}

/// Raw output block returned by one plugin call.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub header: Value,
    pub data: Vec<u8>,
    /// Bounded UTF-8-lossy messages written through `zc.log` during this call.
    pub logs: Vec<String>,
}

struct HostState {
    store_limits: wasmi::StoreLimits,
    logs: Vec<String>,
    log_bytes: usize,
}

impl HostState {
    fn new(limits: Limits) -> Self {
        Self {
            store_limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes())
                .table_elements(MAX_TABLE_ELEMENTS)
                .instances(1)
                .memories(1)
                .tables(MAX_TABLES)
                .build(),
            logs: Vec::new(),
            log_bytes: 0,
        }
    }

    fn push_log(&mut self, text: String) {
        if self.logs.len() >= MAX_LOG_MESSAGES || self.log_bytes >= MAX_LOG_BYTES {
            return;
        }
        let remaining = MAX_LOG_BYTES - self.log_bytes;
        let mut text = text;
        if text.len() > remaining {
            let mut end = remaining;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.log_bytes += text.len();
        self.logs.push(text);
    }
}

fn engine() -> Engine {
    let mut config = Config::default();
    config.consume_fuel(true);
    config.compilation_mode(CompilationMode::Eager);
    config.ignore_custom_sections(true);
    Engine::new(&config)
}

fn host_log(mut caller: Caller<'_, HostState>, ptr: i32, len: i32) {
    if ptr < 0 || len < 0 {
        return;
    }
    let len = len as usize;
    if len > MAX_LOG_BYTES {
        return;
    }
    let Some(memory) = caller
        .get_export("memory")
        .and_then(wasmi::Extern::into_memory)
    else {
        return;
    };
    let text = {
        let memory_bytes = memory.data(&caller);
        let start = ptr as usize;
        let Some(end) = start.checked_add(len) else {
            return;
        };
        if end > memory_bytes.len() {
            return;
        }
        String::from_utf8_lossy(&memory_bytes[start..end]).into_owned()
    };
    caller.data_mut().push_log(text);
}

fn make_linker(engine: &Engine) -> Result<Linker<HostState>, HostError> {
    let mut linker = Linker::new(engine);
    linker
        .func_wrap("zc", "log", host_log)
        .map_err(|err| HostError::InvalidModule(format!("failed to define zc.log: {err}")))?;
    Ok(linker)
}

fn same_signature(ty: &wasmi::FuncType, params: &[ValType], results: &[ValType]) -> bool {
    ty.params() == params && ty.results() == results
}

fn describe_type(ty: &ExternType) -> String {
    match ty {
        ExternType::Func(func) => {
            format!("func({:?}) -> {:?}", func.params(), func.results())
        }
        ExternType::Global(_) => "global".to_owned(),
        ExternType::Table(_) => "table".to_owned(),
        ExternType::Memory(_) => "memory".to_owned(),
    }
}

fn execution_error(err: wasmi::Error, action: &str) -> HostError {
    if err.as_trap_code() == Some(TrapCode::OutOfFuel) {
        HostError::FuelExhausted
    } else if let Some(code) = err.as_trap_code() {
        HostError::Trap(format!("{action}: {code}"))
    } else {
        HostError::Trap(format!("{action}: {err}"))
    }
}

fn instantiate_error(err: wasmi::Error) -> HostError {
    if err.as_trap_code() == Some(TrapCode::OutOfFuel) {
        HostError::FuelExhausted
    } else if let Some(code) = err.as_trap_code() {
        HostError::Start(format!("start trapped: {code}"))
    } else {
        HostError::Instantiate(err.to_string())
    }
}

fn checked_range(ptr: i32, len: usize, memory_len: usize, what: &str) -> Result<usize, HostError> {
    if ptr < 0 {
        return Err(HostError::BadPointer(format!(
            "{what} pointer is negative ({ptr})"
        )));
    }
    let start = ptr as usize;
    let end = start
        .checked_add(len)
        .ok_or_else(|| HostError::BadPointer(format!("{what} range overflows usize")))?;
    if end > memory_len {
        return Err(HostError::BadPointer(format!(
            "{what} range {start}..{end} is outside memory of {memory_len} bytes"
        )));
    }
    Ok(start)
}

/// A compiled, validated plugin module. The compilation is reused while every call receives
/// a fresh store and instance, so mutable module state cannot leak between calls.
pub struct Module {
    engine: Engine,
    module: wasmi::Module,
    linker: Linker<HostState>,
}

impl std::fmt::Debug for Module {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Module").finish_non_exhaustive()
    }
}

impl Module {
    /// Compiles and validates a WebAssembly binary.
    ///
    /// Modules may import only `zc.log(i32, i32)`. They must export a 32-bit `memory`
    /// and `zc_alloc(i32) -> i32`. A fresh probe instance is created here as well so
    /// trapping or nonterminating `start` functions are rejected at load time.
    pub fn load(bytes: &[u8]) -> Result<Self, HostError> {
        let engine = engine();
        let module = wasmi::Module::new(&engine, bytes)
            .map_err(|err| HostError::Compile(err.to_string()))?;
        Self::validate_imports_and_exports(&module)?;
        let linker = make_linker(&engine)?;
        let out = Self {
            engine,
            module,
            linker,
        };
        out.probe_start()?;
        Ok(out)
    }

    fn validate_imports_and_exports(module: &wasmi::Module) -> Result<(), HostError> {
        for import in module.imports() {
            let valid_log = import.module() == "zc"
                && import.name() == "log"
                && matches!(
                    import.ty(),
                    ExternType::Func(ty)
                        if same_signature(ty, &[ValType::I32, ValType::I32], &[])
                );
            if !valid_log {
                return Err(HostError::InvalidModule(format!(
                    "unsupported import `{}`.`{}` ({}); only zc.log(i32, i32) is available",
                    import.module(),
                    import.name(),
                    describe_type(import.ty())
                )));
            }
        }

        match module.get_export("memory") {
            Some(ExternType::Memory(memory)) if !memory.is_64() => {
                let initial_bytes = memory.minimum().saturating_mul(65_536);
                if initial_bytes > MAX_MEMORY_BYTES as u64 {
                    return Err(HostError::InvalidModule(format!(
                        "memory starts at {initial_bytes} bytes, above the {MAX_MEMORY_BYTES} byte limit"
                    )));
                }
            }
            Some(other) => {
                return Err(HostError::InvalidModule(format!(
                    "`memory` export is {}, not a 32-bit memory",
                    describe_type(&other)
                )));
            }
            None => {
                return Err(HostError::MissingExport(
                    "modules must export `memory`".to_owned(),
                ));
            }
        }

        match module.get_export("zc_alloc") {
            Some(ExternType::Func(ty)) if same_signature(&ty, &[ValType::I32], &[ValType::I32]) => {
            }
            Some(ExternType::Func(ty)) => {
                return Err(HostError::InvalidSignature(format!(
                    "zc_alloc must be (i32) -> i32, got ({:?}) -> {:?}",
                    ty.params(),
                    ty.results()
                )));
            }
            Some(other) => {
                return Err(HostError::InvalidModule(format!(
                    "zc_alloc export is {}, not a function",
                    describe_type(&other)
                )));
            }
            None => {
                return Err(HostError::MissingExport(
                    "modules must export `zc_alloc`".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn validate_function_export(&self, function: &str) -> Result<(), HostError> {
        match self.module.get_export(function) {
            Some(ExternType::Func(ty))
                if same_signature(&ty, &[ValType::I32, ValType::I32], &[ValType::I64]) =>
            {
                Ok(())
            }
            Some(ExternType::Func(ty)) => Err(HostError::InvalidSignature(format!(
                "{function} must be (i32, i32) -> i64, got ({:?}) -> {:?}",
                ty.params(),
                ty.results()
            ))),
            Some(other) => Err(HostError::InvalidModule(format!(
                "{function} export is {}, not a function",
                describe_type(&other)
            ))),
            None => Err(HostError::MissingExport(format!(
                "module does not export `{function}`"
            ))),
        }
    }

    fn instantiate(
        &self,
        limits: Limits,
    ) -> Result<(wasmi::Store<HostState>, wasmi::Instance), HostError> {
        let mut store = wasmi::Store::new(&self.engine, HostState::new(limits));
        store.limiter(|state| &mut state.store_limits);
        store
            .set_fuel(limits.fuel)
            .map_err(|err| HostError::Instantiate(format!("failed to configure fuel: {err}")))?;
        let instance = self
            .linker
            .instantiate_and_start(&mut store, &self.module)
            .map_err(instantiate_error)?;
        Ok((store, instance))
    }

    fn probe_start(&self) -> Result<(), HostError> {
        self.instantiate(Limits::default()).map(drop)
    }

    /// Calls one exported plugin function with an already-encoded input block.
    ///
    /// All pointer arithmetic is checked before memory access. The output is copied out of
    /// the instance before that instance is dropped, then decoded as a plugin block.
    pub fn call(
        &self,
        function: &str,
        header: &Value,
        data: &[u8],
        limits: Limits,
    ) -> Result<Output, HostError> {
        self.validate_function_export(function)?;
        let input = encode_block(header, data)?;
        if input.len() > i32::MAX as usize {
            return Err(HostError::InvalidInput(format!(
                "input block is {} bytes, above the i32 ABI limit",
                input.len()
            )));
        }
        if input.len() > limits.memory_bytes() {
            return Err(HostError::InvalidInput(format!(
                "input block is {} bytes, above the {} byte memory limit",
                input.len(),
                limits.memory_bytes()
            )));
        }

        let (mut store, instance) = self.instantiate(limits)?;
        let memory = instance.get_memory(&store, "memory").ok_or_else(|| {
            HostError::MissingExport("instance has no exported memory".to_owned())
        })?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "zc_alloc")
            .map_err(|err| HostError::InvalidSignature(format!("zc_alloc: {err}")))?;
        let func = instance
            .get_typed_func::<(i32, i32), i64>(&store, function)
            .map_err(|err| HostError::InvalidSignature(format!("{function}: {err}")))?;

        let input_len = i32::try_from(input.len())
            .map_err(|_| HostError::InvalidInput("input length does not fit i32".to_owned()))?;
        let input_ptr = alloc
            .call(&mut store, input_len)
            .map_err(|err| execution_error(err, "zc_alloc"))?;
        let memory_len = memory.data_size(&store);
        let input_start = checked_range(input_ptr, input.len(), memory_len, "input")?;
        memory
            .write(&mut store, input_start, &input)
            .map_err(|err| HostError::Memory(format!("failed to write input block: {err}")))?;

        let packed = func
            .call(&mut store, (input_ptr, input_len))
            .map_err(|err| execution_error(err, function))?;
        let packed = packed as u64;
        let output_ptr_u32 = (packed >> 32) as u32;
        let output_len_u32 = (packed & 0xffff_ffff) as u32;
        if output_ptr_u32 > i32::MAX as u32 {
            return Err(HostError::BadPointer(format!(
                "output pointer {} does not fit a non-negative i32",
                output_ptr_u32
            )));
        }
        if output_len_u32 as usize > limits.output_bytes() {
            return Err(HostError::InvalidOutput(format!(
                "output block is {} bytes, above the {} byte limit",
                output_len_u32,
                limits.output_bytes()
            )));
        }
        let output_len = output_len_u32 as usize;
        let output_ptr = output_ptr_u32 as i32;
        let memory_len = memory.data_size(&store);
        let output_start = checked_range(output_ptr, output_len, memory_len, "output")?;
        let mut encoded = vec![0_u8; output_len];
        memory
            .read(&store, output_start, &mut encoded)
            .map_err(|err| HostError::Memory(format!("failed to read output block: {err}")))?;
        let (header, data) = decode_block(&encoded, limits.output_bytes())?;
        let state = store.into_data();
        Ok(Output {
            header,
            data,
            logs: state.logs,
        })
    }

    /// Measures fresh-instance creation without invoking a plugin function.
    ///
    /// This is used by tests and integration diagnostics; it still runs the module `start`
    /// function because that is part of instantiation in the plugin ABI.
    pub fn measure_instantiation(&self, limits: Limits) -> Result<std::time::Duration, HostError> {
        let start = Instant::now();
        self.instantiate(limits)?;
        Ok(start.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_clamp_to_api_hard_caps() {
        let limits = Limits {
            fuel: 1,
            memory_bytes: usize::MAX,
            output_bytes: usize::MAX,
        };
        assert_eq!(limits.memory_bytes(), MAX_MEMORY_BYTES);
        assert_eq!(limits.output_bytes(), MAX_OUTPUT_BYTES);
    }
}
