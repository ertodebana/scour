//! Command line interface and persisted configuration.

use std::path::PathBuf;

use clap::Parser;

use crate::fs::scanner::{default_jobs, ScanOptions};
use crate::util::human::parse_size;

/// SCOUR — find what's buried.
#[derive(Debug, Parser)]
#[command(
    name = "scour",
    version,
    about = "SCOUR — find what's buried. A fast terminal disk explorer and filesystem analyst.",
    long_about = "SCOUR scans a directory tree, shows where the space actually went, and lets \
you investigate duplicates, forgotten files and oversized directories from the terminal.\n\n\
SCOUR never deletes anything on its own. Cleanup is an explicit, confirmed action, and the \
reversible path (moving entries into a trash directory) is always offered.",
    after_help = "EXAMPLES:\n  scour                     scan the current directory\n  scour /var               scan a system directory\n  scour ~/Downloads        scan a user directory\n  scour / --max-depth 3    scan only the top three levels"
)]
pub struct Cli {
    /// Directory to scan. Defaults to the current directory.
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: PathBuf,

    /// Follow symbolic links instead of recording them as leaf entries.
    #[arg(long)]
    pub follow_symlinks: bool,

    /// Descend into directories that live on another filesystem.
    #[arg(long)]
    pub cross_device: bool,

    /// Limit how deep the scan goes.
    #[arg(long, value_name = "N")]
    pub max_depth: Option<u16>,

    /// Report apparent file sizes instead of disk usage (like `du
    /// --apparent-size`).
    #[arg(long)]
    pub apparent_size: bool,

    /// Skip hidden files and directories.
    #[arg(long)]
    pub no_hidden: bool,

    /// Only report files at least this large (e.g. 50M).
    #[arg(long, value_name = "SIZE")]
    pub min_size: Option<String>,

    /// Directory used for the reversible cleanup action.
    #[arg(long, value_name = "DIR")]
    pub trash_dir: Option<PathBuf>,

    /// Number of worker threads used while scanning.
    #[arg(short, long, value_name = "N")]
    pub jobs: Option<usize>,

    /// Hash files to find duplicates right after the scan. Without it the
    /// pass only runs when the duplicates view is opened.
    #[arg(long)]
    pub duplicates: bool,

    /// Accepted for compatibility; duplicate detection is opt-in now.
    #[arg(long, hide = true, conflicts_with = "duplicates")]
    pub no_duplicates: bool,

    /// Hash only the head and tail of large files. Much faster, but the
    /// duplicate list can contain false positives.
    #[arg(long)]
    pub quick_hash: bool,

    /// Start with the largest-files view instead of the explorer.
    #[arg(long)]
    pub largest: bool,
}

/// Values read from the optional configuration file.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// Directory used for the reversible cleanup action.
    pub trash_dir: Option<PathBuf>,
    /// Number of worker threads.
    pub jobs: Option<usize>,
    /// Run duplicate detection right after every scan.
    pub duplicates: Option<bool>,
}

impl Config {
    /// Location of the configuration file.
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("scour").join("config.toml"))
    }

    /// Read the configuration file, ignoring anything that cannot be parsed.
    pub fn load() -> Config {
        let config = Config::default();
        let Some(path) = Config::path() else {
            return config;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return config;
        };
        Config::parse(&text)
    }

    /// Parse the configuration text, ignoring anything that is not understood.
    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim().trim_matches('"').trim_matches('\'');
            match key {
                "trash_dir" => config.trash_dir = Some(PathBuf::from(value)),
                "jobs" => config.jobs = value.parse().ok(),
                "duplicates" => config.duplicates = value.parse().ok(),
                _ => {}
            }
        }
        config
    }
}

/// Fully resolved runtime options.
#[derive(Debug, Clone)]
pub struct Settings {
    /// How the filesystem is walked.
    pub scan: ScanOptions,
    /// Where the reversible cleanup action puts entries.
    pub trash_dir: PathBuf,
    /// Whether the duplicate detection pass runs right after the scan.
    pub detect_duplicates: bool,
    /// Whether hashing only samples the head and tail of large files.
    pub quick_hash: bool,
    /// Whether the largest-files view is opened first.
    pub initial_view_is_largest: bool,
    /// Initial size filter derived from `--min-size`.
    pub initial_min_size: Option<u64>,
}

impl Settings {
    /// Combine command line arguments and the configuration file.
    pub fn resolve(cli: &Cli, config: &Config) -> anyhow::Result<Settings> {
        let root = crate::fs::scanner::absolutize(&cli.path);
        let initial_min_size = match &cli.min_size {
            Some(raw) => Some(parse_size(raw).ok_or_else(|| {
                anyhow::anyhow!("invalid size '{raw}': try 10M, 1G or 512K")
            })?),
            None => None,
        };

        let jobs = cli
            .jobs
            .or(config.jobs)
            .unwrap_or_else(default_jobs)
            .max(1);

        let trash_dir = cli
            .trash_dir
            .clone()
            .or_else(|| config.trash_dir.clone())
            .unwrap_or_else(crate::cleanup::default_trash_dir);

        Ok(Settings {
            scan: ScanOptions {
                root,
                follow_symlinks: cli.follow_symlinks,
                cross_devices: cli.cross_device,
                max_depth: cli.max_depth,
                hidden: !cli.no_hidden,
                jobs,
                apparent_size: cli.apparent_size,
            },
            trash_dir,
            detect_duplicates: !cli.no_duplicates
                && (cli.duplicates || config.duplicates.unwrap_or(false)),
            quick_hash: cli.quick_hash,
            initial_view_is_largest: cli.largest,
            initial_min_size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_accepts_a_path() {
        let cli = Cli::try_parse_from(["scour", "/var"]).unwrap();
        assert_eq!(cli.path, PathBuf::from("/var"));
        assert!(!cli.follow_symlinks);
    }

    #[test]
    fn cli_defaults_to_the_current_directory() {
        let cli = Cli::try_parse_from(["scour"]).unwrap();
        assert_eq!(cli.path, PathBuf::from("."));
    }

    #[test]
    fn settings_resolve_the_trash_directory() {
        let cli = Cli::try_parse_from(["scour", "/tmp", "--trash-dir", "/var/tmp/trash"]).unwrap();
        let settings = Settings::resolve(&cli, &Config::default()).unwrap();
        assert_eq!(settings.trash_dir, PathBuf::from("/var/tmp/trash"));
        assert_eq!(settings.scan.root, PathBuf::from("/tmp"));
    }

    #[test]
    fn duplicate_detection_is_opt_in() {
        let resolve = |args: &[&str], config: &Config| {
            let cli = Cli::try_parse_from(args).unwrap();
            Settings::resolve(&cli, config).unwrap().detect_duplicates
        };
        let none = Config::default();
        let on = Config::parse("duplicates = true\n");
        assert!(!resolve(&["scour"], &none));
        assert!(resolve(&["scour", "--duplicates"], &none));
        assert!(!resolve(&["scour", "--no-duplicates"], &none));
        assert!(resolve(&["scour"], &on));
        assert!(!resolve(&["scour", "--no-duplicates"], &on));
    }

    #[test]
    fn invalid_sizes_are_rejected() {
        let cli = Cli::try_parse_from(["scour", "--min-size", "banana"]).unwrap();
        assert!(Settings::resolve(&cli, &Config::default()).is_err());
    }
}
