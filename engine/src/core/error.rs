//! Error catalog and the fixed error format (yapılacaklar.md section 8.3).
//! The labels `ölçülen`, `sınır`, `düzelt`, `bilgi` are part of the fixed format.

use std::fmt;

pub struct ErrorInfo {
    pub code: &'static str,
    pub name: &'static str,
    pub cause: &'static str,
    pub fix: &'static str,
}

macro_rules! catalog {
    ($($id:ident = $code:literal, $name:literal, $cause:literal, $fix:literal;)*) => {
        $(pub const $id: &ErrorInfo = &ErrorInfo { code: $code, name: $name, cause: $cause, fix: $fix };)*
        pub const CATALOG: &[&ErrorInfo] = &[$($id),*];
    };
}

catalog! {
    UNKNOWN_COMMAND = "E0001", "unknown_command",
        "The first argument is not an angine command.",
        "Run `angine help` and use one of the listed commands.";
    UNKNOWN_ARGUMENT = "E0002", "unknown_argument",
        "The command received a flag or positional argument it does not accept.",
        "Remove it, or check the accepted flags with `angine help`.";
    MISSING_VALUE = "E0003", "missing_value",
        "A flag that needs a value was last on the line, or a required argument is absent.",
        "Pass the value, for example `--frames 600`, or `angine explain E0001`.";
    BAD_VALUE = "E0004", "bad_value",
        "A flag value could not be parsed or is out of range.",
        "Use a whole number of at least 1 for --frames, and 0 or more for --warmup.";
    UNKNOWN_ERROR_CODE = "E0005", "unknown_error_code",
        "`angine explain` was given a code that is not in the catalog.",
        "Use a code printed in an error message, for example E0001. The error shows all valid codes.";
    VULKAN_LOADER_MISSING = "E0100", "vulkan_loader_missing",
        "The Vulkan loader library (libvulkan.so.1) could not be loaded.",
        "Install the Vulkan loader and a GPU driver (Linux: vulkan-icd-loader plus vulkan-intel, vulkan-radeon or nvidia-utils).";
    NO_SUITABLE_GPU = "E0101", "no_suitable_gpu",
        "No GPU offers Vulkan 1.3, dynamic rendering, synchronization2 and a graphics queue that can present.",
        "Update the GPU driver. Run `vulkaninfo --summary` to see what the driver reports.";
    WINDOW_FAILED = "E0102", "window_failed",
        "The window system refused to create an event loop or a window.",
        "Run from a graphical session. Check WAYLAND_DISPLAY or DISPLAY is set and reachable from this shell.";
    VULKAN_CALL_FAILED = "E0103", "vulkan_call_failed",
        "A Vulkan call returned an error result.",
        "Look up the VkResult named in the message. With validation layers installed, rerun a dev build for details.";
    BENCH_INCOMPLETE = "E0104", "bench_incomplete",
        "The window was closed before all requested frames were rendered.",
        "Keep the window open until the bench prints its report, and do not minimize it.";
    ARENA_EXHAUSTED = "E0200", "arena_exhausted",
        "An arena allocation did not fit in its fixed capacity. Arenas never grow.",
        "Raise the arena capacity at construction, or allocate less per frame. `high_water()` shows the real peak.";
    INPUT_FILE_UNREADABLE = "E0201", "input_file_unreadable",
        "The input bindings file could not be opened or read.",
        "Check the path and permissions of the .ron file.";
    INPUT_FILE_INVALID = "E0202", "input_file_invalid",
        "The input bindings file is not valid RON for the expected schema (unknown field, wrong variant, syntax).",
        "Fix the line and column shown. Valid names: see docs/ai/input.md. Example: actions: { \"jump\": [Key(Space)] }.";
    INPUT_BINDING_EMPTY = "E0203", "input_binding_empty",
        "An action or axis has an empty binding list, or an empty name.",
        "Give it at least one binding, or delete it from the file.";
    INPUT_BINDING_DUPLICATE = "E0204", "input_binding_duplicate",
        "The same binding is listed twice for one action or axis.",
        "Remove the duplicate entry.";
    INPUT_BINDING_CONFLICT = "E0205", "input_binding_conflict",
        "One key, mouse button or pad button is bound to two different actions.",
        "Keep the binding on one action only, or choose another key for one of them.";
    INPUT_TOO_MANY = "E0206", "input_too_many",
        "More than 64 actions or more than 8 axes are defined.",
        "Merge or remove actions or axes. The limits keep per-step input a small fixed-size record.";
    INPUT_VALUE_OUT_OF_RANGE = "E0207", "input_value_out_of_range",
        "A deadzone is outside 0.0..1.0 (1.0 excluded), or a scale is not a finite number, or neg and pos are the same key.",
        "Use deadzone 0.0..0.99, a finite scale, and two different keys for a key axis.";
    RECORDING_INVALID = "E0208", "recording_invalid",
        "The input recording is malformed, has an unsupported version, or was made for different actions or axes.",
        "Record again with the current bindings, or load the bindings file the recording was made with.";
    RECORDING_FILE_FAILED = "E0209", "recording_file_failed",
        "The input recording file could not be read or written.",
        "Check the path, permissions and free disk space.";
    GAMEPAD_UNAVAILABLE = "E0210", "gamepad_unavailable",
        "The gamepad backend (gilrs) could not start. Keyboard and mouse still work.",
        "Check that udev is available and /dev/input is readable by this user, or continue without a gamepad.";
    SYSTEM_RATE_INVALID = "E0300", "system_rate_invalid",
        "A system requested Hz(0), Hz above 60, or mismatched Rate::Event and its registration method.",
        "Use Rate::EveryStep or Rate::Hz(1..=60) with add_system, and Rate::Event with add_event_system.";
    SYSTEM_SPEC_INVALID = "E0301", "system_spec_invalid",
        "A system declared an empty name, budget_us of 0, or bound an event system to a zero-capacity queue.",
        "Give SystemSpec a non-empty name, budget_us >= 1, and an EventQueue with capacity >= 1.";
    SYSTEM_NAME_DUPLICATE = "E0302", "system_name_duplicate",
        "Two systems with the same SystemSpec::name were registered in one scheduler.",
        "Give every registered system a unique name so timing reports and budgets.ron stay unambiguous.";
    BUDGET_FILE_UNREADABLE = "E0303", "budget_file_unreadable",
        "The budgets.ron override file could not be opened or read.",
        "Check the path and permissions of budgets.ron, or pass None when no override file is used.";
    BUDGET_FILE_INVALID = "E0304", "budget_file_invalid",
        "budgets.ron is not a valid RON map of unique system names to integer microsecond budgets.",
        "Fix the RON syntax or duplicate key. Expected format: { \"door\": 80, \"patrol\": 200 }.";
    BUDGET_UNKNOWN_SYSTEM = "E0305", "budget_unknown_system",
        "budgets.ron names a system that is not registered in the scheduler.",
        "Use one of the registered system names shown in sınır, or delete the stale entry from budgets.ron.";
    BUDGET_VALUE_INVALID = "E0306", "budget_value_invalid",
        "A budget override in budgets.ron is zero, negative, or exceeds u32::MAX microseconds.",
        "Use an integer microsecond budget of at least 1 (a 60 Hz step is 16667 us).";
    GPU_OUT_OF_MEMORY = "E0400", "gpu_out_of_memory",
        "No matching Vulkan memory type exists, or the GPU allocator / shared geometry buffer ran out of space.",
        "Free unused meshes/textures, lower asset sizes, or raise the buffer/slab capacity in RenderConfig.";
    INVALID_MESH_DATA = "E0401", "invalid_mesh_data",
        "Mesh creation received empty vertices/indices, an index count not divisible by 3, or an out-of-bounds vertex index.",
        "Provide at least 1 triangle (indices.len() >= 3 and divisible by 3) with every index < vertices.len().";
    INVALID_TEXTURE_DATA = "E0402", "invalid_texture_data",
        "Texture array creation received zero dimensions/layers, exceeded GPU limits, or had a mismatched RGBA8 byte length.",
        "Pass non-zero width/height/layers within GPU limits and width * height * layers * 4 RGBA8 bytes.";
    INVALID_MATERIAL = "E0403", "invalid_material",
        "Material referenced a stale TextureArrayHandle or a layer index outside the texture array.",
        "Use a live TextureArrayHandle and a 0-based layer index below texture_array.layers.";
    RESOURCE_POOL_FULL = "E0404", "resource_pool_full",
        "A fixed render pool (meshes, texture arrays, materials) or draw/instance buffer reached capacity.",
        "Despawn unused resources, merge draws, or raise the fixed capacity in RenderConfig at startup.";
    PIPELINE_AFTER_LOAD = "E0405", "pipeline_created_after_load",
        "A graphics pipeline creation was attempted after startup loading locked the pipeline table.",
        "Add the pipeline to the fixed startup pipeline list so all shaders compile during load (R4).";
    SCREENSHOT_FAILED = "E0406", "screenshot_failed",
        "Screenshot GPU readback or PNG file encoding/writing failed.",
        "Ensure the output directory exists and is writable, and that --at is between 1 and --frames.";
    HEADLESS_REQUIRED = "E0407", "headless_required",
        "`angine run` was called without `--headless`; the interactive windowed game loop is not built yet.",
        "Pass `--headless`, for example: `angine run --headless --frames 60 --screenshot out.png`.";
}

pub struct AngineError {
    pub info: &'static ErrorInfo,
    pub subject: String,
    pub measured: String,
    pub limit: String,
}

impl AngineError {
    pub fn new(
        info: &'static ErrorInfo,
        subject: impl Into<String>,
        measured: impl Into<String>,
        limit: impl Into<String>,
    ) -> Self {
        Self { info, subject: subject.into(), measured: measured.into(), limit: limit.into() }
    }

    pub fn vulkan(call: &str, result: impl fmt::Debug) -> Self {
        Self::new(VULKAN_CALL_FAILED, call, format!("{result:?}"), "VK_SUCCESS")
    }
}

impl fmt::Display for AngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} {}  {}", self.info.code, self.info.name, self.subject)?;
        writeln!(f, "  ölçülen: {}   sınır: {}", self.measured, self.limit)?;
        writeln!(f, "  düzelt: {}", self.info.fix)?;
        write!(f, "  bilgi: angine explain {}", self.info.code)
    }
}

impl fmt::Debug for AngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for AngineError {}

/// Adds the failing call name to a Vulkan result.
pub trait VkCtx<T> {
    fn ctx(self, call: &str) -> Result<T, AngineError>;
}

impl<T> VkCtx<T> for Result<T, ash::vk::Result> {
    fn ctx(self, call: &str) -> Result<T, AngineError> {
        self.map_err(|r| AngineError::vulkan(call, r))
    }
}

/// Finds a catalog entry by code, case-insensitive.
pub fn lookup(code: &str) -> Option<&'static ErrorInfo> {
    CATALOG.iter().copied().find(|e| e.code.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_has_four_lines_in_fixed_order() {
        let e = AngineError::new(BAD_VALUE, "--frames", "abc", "integer >= 1");
        let s = e.to_string();
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "E0004 bad_value  --frames");
        assert!(lines[1].starts_with("  ölçülen: abc   sınır: integer >= 1"));
        assert!(lines[2].starts_with("  düzelt: "));
        assert_eq!(lines[3], "  bilgi: angine explain E0004");
    }

    #[test]
    fn catalog_codes_unique_and_lookup_works() {
        for (i, a) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|b| b.code != a.code), "duplicate {}", a.code);
        }
        assert_eq!(lookup("e0101").map(|e| e.name), Some("no_suitable_gpu"));
        assert!(lookup("E9999").is_none());
    }
}
