//! Classification of files into coarse categories for the type breakdown view.

/// A coarse family a file belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
    Data,
    Log,
    DiskImage,
    Executable,
    Font,
    System,
    Other,
}

impl Category {
    /// Display name used in the type breakdown.
    pub fn label(&self) -> &'static str {
        match self {
            Category::Image => "Images",
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Document => "Documents",
            Category::Archive => "Archives",
            Category::Code => "Code",
            Category::Data => "Data",
            Category::Log => "Logs",
            Category::DiskImage => "Disk images",
            Category::Executable => "Executables",
            Category::Font => "Fonts",
            Category::System => "System",
            Category::Other => "Other",
        }
    }

    /// Every category in display order.
    pub fn all() -> &'static [Category] {
        &[
            Category::Image,
            Category::Video,
            Category::Audio,
            Category::Document,
            Category::Archive,
            Category::Code,
            Category::Data,
            Category::Log,
            Category::DiskImage,
            Category::Executable,
            Category::Font,
            Category::System,
            Category::Other,
        ]
    }
}

/// Lower-case extension of a file name, without the dot.
pub fn extension_of(name: &str) -> Option<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let Some(dot) = base.rfind('.') else {
        return None;
    };
    if dot == 0 || dot + 1 >= base.len() {
        return None;
    }
    Some(base[dot + 1..].to_ascii_lowercase())
}

/// Classify a file by its extension.
pub fn classify(name: &str) -> Category {
    let Some(ext) = extension_of(name) else {
        return Category::Other;
    };
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "tif" | "tiff" | "heic" | "heif"
        | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "xcf" | "avif" | "ico" | "ppm" => {
            Category::Image
        }
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg" | "ts"
        | "vob" | "rm" | "rmvb" | "m2ts" | "ogv" | "3gp" => Category::Video,
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "oga" | "m4a" | "wma" | "opus" | "aiff" | "aif"
        | "ape" | "mka" => Category::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf"
        | "txt" | "md" | "markdown" | "epub" | "mobi" | "djvu" | "tex" | "pages" | "numbers" => {
            Category::Document
        }
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "lz4" | "7z" | "rar" | "lz" | "lzma"
        | "cab" | "cbz" | "cbr" | "ar" | "deb" | "rpm" | "apk" | "jar" | "war" => Category::Archive,
        "rs" | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "py" | "js" | "mjs" | "cjs" | "tsx"
        | "jsx" | "go" | "java" | "kt" | "kts" | "rb" | "php" | "pl" | "pm" | "lua" | "r"
        | "swift" | "cs" | "fs" | "scala" | "clj" | "ex" | "exs" | "erl" | "hs" | "ml" | "dart"
        | "zig" | "nim" | "vue" | "svelte" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd"
        | "sql" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "vim" | "el" | "asm" | "s" => {
            Category::Code
        }
        "csv" | "tsv" | "db" | "sqlite" | "sqlite3" | "parquet" | "avro" | "arrow" | "json" | "jsonl"
        | "yaml" | "yml" | "toml" | "xml" | "ini" | "cfg" | "conf" | "plist" | "ndjson" => {
            Category::Data
        }
        "log" | "out" | "err" | "trace" | "journal" | "dmesg" | "access" | "error" | "debug" => {
            Category::Log
        }
        "iso" | "img" | "dmg" | "vhd" | "vhdx" | "vmdk" | "qcow" | "qcow2" | "vdi" | "squashfs"
        | "efi" => Category::DiskImage,
        "exe" | "dll" | "so" | "bin" | "elf" | "appimage" | "msi" | "ko" => Category::Executable,
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "pfb" | "bdf" | "pcf" => Category::Font,
        "service" | "socket" | "timer" | "desktop" | "device" | "rules" | "patch" | "diff" | "lock"
        | "pid" | "sock" => Category::System,
        _ => Category::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_extensions() {
        assert_eq!(extension_of("movie.MKV"), Some("mkv".into()));
        assert_eq!(extension_of("archive.tar.gz"), Some("gz".into()));
        assert_eq!(extension_of("noextension"), None);
        assert_eq!(extension_of(".hidden"), None);
        assert_eq!(extension_of("trailing."), None);
    }

    #[test]
    fn classifies_known_types() {
        assert_eq!(classify("a.png"), Category::Image);
        assert_eq!(classify("a.mkv"), Category::Video);
        assert_eq!(classify("a.rs"), Category::Code);
        assert_eq!(classify("a.iso"), Category::DiskImage);
        assert_eq!(classify("a.weirdext"), Category::Other);
        assert_eq!(classify("README"), Category::Other);
    }
}
