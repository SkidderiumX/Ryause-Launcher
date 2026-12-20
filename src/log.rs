//! Log line classification for the console filter (Info / Warn / Error).

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info = 0,
    Warn = 1,
    Error = 2,
}

impl Level {
    pub fn label(&self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERR ",
        }
    }

    /// Minecraft/Forge logs look like `[12:00:00] [Client thread/INFO]: ...`.
    /// Anything with ERROR/Exception/SEVERE/FATAL is an error, WARN(ING) is a warning,
    /// everything else (including stack-trace continuation lines) stays Info.
    pub fn classify(line: &str) -> Level {
        let upper = line.to_ascii_uppercase();
        if upper.contains("[ERROR]")
            || upper.contains("ERROR]")
            || upper.contains("SEVERE")
            || upper.contains("FATAL")
            || upper.contains("EXCEPTION")
            || upper.contains("STACKTRACE")
        {
            return Level::Error;
        }
        if upper.contains("[WARN]") || upper.contains("WARN]") || upper.contains("WARNING") {
            return Level::Warn;
        }
        Level::Info
    }
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub level: Level,
    pub text: String,
}

impl LogLine {
    pub fn new(text: String) -> Self {
        let level = Level::classify(&text);
        Self { level, text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_minecraft_lines() {
        assert_eq!(Level::classify("[12:00:00] [Client thread/INFO]: Setting user: x"), Level::Info);
        assert_eq!(Level::classify("[12:00:00] [Client thread/WARN]: Failed to load"), Level::Warn);
        assert_eq!(Level::classify("[12:00:00] [main/ERROR]: boom"), Level::Error);
        assert_eq!(Level::classify("java.lang.RuntimeException: crash"), Level::Error);
        assert_eq!(Level::classify("\tat net.minecraft.Main.main(SourceFile:1)"), Level::Info);
        assert_eq!(Level::classify("Loading resources..."), Level::Info);
    }
}
