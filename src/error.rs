use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    ConfigParse(String),
    RuleCompile(String),
    StartupRegistry(String),
    Io(String),
    Win32(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::ConfigParse(msg) => write!(f, "{}", msg),
            AppError::RuleCompile(msg) => write!(f, "{}", msg),
            AppError::StartupRegistry(msg) => write!(f, "{}", msg),
            AppError::Io(msg) => write!(f, "{}", msg),
            AppError::Win32(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for AppError {}
