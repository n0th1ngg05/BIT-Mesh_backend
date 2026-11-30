//! Production / testbench switch (master blueprint 9.3, 12).
use crate::config::ConfigError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Production,
    Testbench,
}

impl Mode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Production => "production",
            Mode::Testbench => "testbench",
        }
    }
}

/// `None` (variable unset) means production. Anything but the exact names is an error.
pub fn read_mode(value: Option<&str>) -> Result<Mode, ConfigError> {
    match value {
        None | Some("production") => Ok(Mode::Production),
        Some("testbench") => Ok(Mode::Testbench),
        Some(other) => Err(ConfigError::BadMode(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_is_production() {
        assert_eq!(read_mode(None).unwrap(), Mode::Production);
    }

    #[test]
    fn exact_names_are_accepted() {
        assert_eq!(read_mode(Some("testbench")).unwrap(), Mode::Testbench);
        assert_eq!(read_mode(Some("production")).unwrap(), Mode::Production);
    }

    #[test]
    fn anything_else_stops_startup() {
        for bad in ["Testbench", "", "test", " testbench", "testbench ", "PRODUCTION"] {
            let err = read_mode(Some(bad)).unwrap_err();
            assert!(err.to_string().contains("BITMESH_MODE"), "{bad:?}: {err}");
        }
    }
}
