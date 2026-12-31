//! One import-free wasm32 instance per approved action snapshot.

const MAX_IMAGE: usize = 64 * 1024 * 1024;
const MAX_MEMORY: usize = 128 * 1024 * 1024;
const MAX_FUEL: u64 = 50_000_000;
const FUEL_SLICE: u64 = 100_000;

pub(super) fn run(
    image: &[u8],
    request: &[u8],
    cancelled: &std::sync::atomic::AtomicBool,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, String> {
    let budget = Budget {
        cancelled,
        deadline,
        unissued: MAX_FUEL,
    };
    execute(image, request, budget)
}

struct Budget<'a> {
    cancelled: &'a std::sync::atomic::AtomicBool,
    deadline: std::time::Instant,
    unissued: u64,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), String> {
        crate::scripts::check(self.cancelled, self.deadline)
    }

    // Keep unused fuel across both allocations and the entry point. A single
    // bulk operation can cost more than one slice and must fit the total budget.
    fn refuel(
        &mut self,
        store: &mut wasmi::Store<wasmi::StoreLimits>,
        required: u64,
    ) -> Result<(), String> {
        let left = store.get_fuel().map_err(wasm_error)?;
        let grant = required
            .max(FUEL_SLICE)
            .saturating_sub(left)
            .min(self.unissued);
        if left + grant < required {
            return Err("WebAssembly extension exhausted its fuel budget.".into());
        }
        self.unissued -= grant;
        store.set_fuel(left + grant).map_err(wasm_error)
    }

    fn call<P: wasmi::WasmParams>(
        &mut self,
        store: &mut wasmi::Store<wasmi::StoreLimits>,
        func: &wasmi::TypedFunc<P, i32>,
        params: P,
    ) -> Result<i32, String> {
        self.check()?;
        self.refuel(store, 1)?;
        let mut outcome = func.call_resumable(&mut *store, params);
        loop {
            self.check()?;
            match outcome.map_err(wasm_error)? {
                wasmi::TypedResumableCall::Finished(value) => return Ok(value),
                wasmi::TypedResumableCall::OutOfFuel(paused) => {
                    self.refuel(store, paused.required_fuel())?;
                    outcome = paused.resume(&mut *store);
                }
                wasmi::TypedResumableCall::HostTrap(_) => {
                    return Err("Unexpected WebAssembly host call.".into());
                }
            }
        }
    }
}

fn wasm_error(error: wasmi::Error) -> String {
    format!("WebAssembly extension failed: {error}")
}

fn execute(image: &[u8], request: &[u8], mut budget: Budget<'_>) -> Result<Vec<u8>, String> {
    budget.check()?;
    if image.len() > MAX_IMAGE || !image.starts_with(b"\0asm") {
        return Err("Expected a WebAssembly binary of at most 64 MiB.".into());
    }
    if request.is_empty() || request.len() > crate::scripts::MAX_INPUT {
        return Err("Expected a nonempty WebAssembly request of at most 32 MiB.".into());
    }

    // Only the ABI calls below may execute guest code. Start functions would
    // run during instantiation, outside the resumable calls.
    let mut config = wasmi::Config::default();
    config
        .consume_fuel(true)
        .allow_start_fn(false)
        .wasm_multi_memory(false)
        .ignore_custom_sections(true)
        .enforced_limits(wasmi::EnforcedLimits::strict());
    let engine = wasmi::Engine::new(&config);
    let module = wasmi::Module::new(&engine, image).map_err(wasm_error)?;
    budget.check()?;
    if module.imports().next().is_some() {
        return Err("WebAssembly extensions cannot use imports.".into());
    }

    let limits = wasmi::StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .memory_size(MAX_MEMORY)
        .tables(1)
        .table_elements(65_536)
        .trap_on_grow_failure(true)
        .build();
    let mut store = wasmi::Store::new(&engine, limits);
    store.limiter(|limits| limits);
    let instance = wasmi::Instance::new(&mut store, &module, &[]).map_err(wasm_error)?;
    let memory = instance
        .get_memory(&store, "memory")
        .filter(|memory| !memory.ty(&store).is_64())
        .ok_or("WebAssembly extension must export wasm32 memory as 'memory'.")?;
    let alloc = instance
        .get_typed_func::<i32, i32>(&store, "velto_alloc_v1")
        .map_err(|_| "Expected velto_alloc_v1(i32) -> i32.")?;
    let entry = instance
        .get_typed_func::<(i32, i32, i32, i32), i32>(&store, "velto_extension_v1")
        .map_err(|_| "Expected velto_extension_v1(i32, i32, i32, i32) -> i32.")?;

    let mut allocate = |len: usize| {
        let ptr = budget.call(&mut store, &alloc, len as i32)?;
        let start = ptr as u32 as usize;
        let end = start
            .checked_add(len)
            .filter(|&end| start != 0 && end <= memory.data_size(&store))
            .ok_or("Invalid WebAssembly buffer allocation.")?;
        Ok::<_, String>(start..end)
    };
    let input = allocate(request.len())?;
    let output = allocate(crate::scripts::MAX_OUTPUT)?;
    if input.start < output.end && output.start < input.end {
        return Err("WebAssembly request and response buffers overlap.".into());
    }
    let params = (
        input.start as i32,
        input.len() as i32,
        output.start as i32,
        output.len() as i32,
    );
    memory.data_mut(&mut store)[input].copy_from_slice(request);
    let written = budget.call(&mut store, &entry, params)?;
    if written <= 0 || written as usize > output.len() {
        return Err("Invalid WebAssembly response length.".into());
    }
    // The guest may have grown its memory, so take a fresh view after the call.
    let reply = memory.data(&store)[output][..written as usize].to_vec();
    budget.check()?;
    Ok(reply)
}

#[cfg(test)]
mod tests;
