//! Decide how to start before constructing a studio, connecting or opening any devices.
use std::ffi::OsString;

#[cfg(target_os = "macos")]
pub(crate) mod finder;
#[cfg(any(windows, target_os = "macos", test))]
mod handoff;
#[cfg(any(windows, target_os = "macos", test))]
mod local;
#[cfg(any(windows, target_os = "macos", test))]
mod open;
#[cfg(any(windows, target_os = "macos", test))]
mod page;

#[cfg(any(windows, target_os = "macos"))]
pub(crate) use page::run;

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn run() -> eframe::Result {
    eprintln!(
        "The project start page requires Windows or macOS. Use velto-gui --port <port> to connect to an engine."
    );
    std::process::exit(1)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Launch {
    Start,
    Editor { port: u16, private: bool },
    BuildInfo,
    InvalidPort,
    Usage,
}

impl Launch {
    pub(super) fn parse(mut args: impl Iterator<Item = OsString>) -> Self {
        let Some(first) = args.next() else {
            return Self::Start;
        };
        if first == "--build-info" && args.next().is_none() {
            return Self::BuildInfo;
        }
        if first != "--port" {
            return Self::Usage;
        }
        let Some(port) = args
            .next()
            .and_then(|p| p.to_str()?.parse::<u16>().ok())
            .filter(|p| *p != 0)
        else {
            return Self::InvalidPort;
        };
        let private = match args.next() {
            None => false,
            Some(arg) if arg == "--editor-bindings" && args.next().is_none() => true,
            _ => return Self::Usage,
        };
        Self::Editor { port, private }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_empty_command_line_opens_the_start_page() {
        let parse = |args: &[&str]| Launch::parse(args.iter().map(OsString::from));
        assert_eq!(parse(&[]), Launch::Start);
        assert_eq!(parse(&["--build-info"]), Launch::BuildInfo);
        assert_eq!(
            parse(&["--port", "47351"]),
            Launch::Editor {
                port: 47351,
                private: false
            }
        );
        assert_eq!(
            parse(&["--port", "65535", "--editor-bindings"]),
            Launch::Editor {
                port: 65535,
                private: true
            }
        );
        for args in [
            &["--port"][..],
            &["--port", "0"],
            &["--port", "-1"],
            &["--port", "65536"],
        ] {
            assert_eq!(parse(args), Launch::InvalidPort);
        }
        for args in [
            &["--editor-bindings"][..],
            &["--build-info", "--port", "1"],
            &["--port", "1", "--bogus"],
            &["Song.veltopack"],
        ] {
            assert_eq!(parse(args), Launch::Usage);
        }
    }
}
