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
