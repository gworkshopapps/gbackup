//! A library of ready-made filters: groups of files most people do not want
//! in a backup. Each one can be switched on or off per plan, alongside the
//! plan's own patterns.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct FilterSet {
    /// Stable name used in settings and on the command line.
    pub id: &'static str,
    pub name: &'static str,
    /// One plain sentence: what it leaves out and why that is safe.
    pub description: &'static str,
    /// A few examples, for showing to people on each kind of computer.
    pub examples_mac: &'static str,
    pub examples_windows: &'static str,
    pub examples_linux: &'static str,
    /// On for new backups unless the user says otherwise.
    pub recommended: bool,
    /// Patterns that apply on every kind of computer. A drive often carries
    /// files from more than one, so clutter from all of them is listed here.
    pub patterns: &'static [&'static str],
    /// Extra patterns for where each system keeps things.
    pub mac: &'static [&'static str],
    pub windows: &'static [&'static str],
    pub linux: &'static [&'static str],
}

impl FilterSet {
    /// Examples for the computer this is running on.
    pub fn examples(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.examples_mac
        } else if cfg!(target_os = "windows") {
            self.examples_windows
        } else {
            self.examples_linux
        }
    }

    /// Patterns in force on this computer.
    pub fn active_patterns(&self) -> impl Iterator<Item = &'static str> {
        let os: &'static [&'static str] = if cfg!(target_os = "macos") {
            self.mac
        } else if cfg!(target_os = "windows") {
            self.windows
        } else {
            self.linux
        };
        self.patterns.iter().chain(os.iter()).copied()
    }
}

pub const LIBRARY: &[FilterSet] = &[
    FilterSet {
        id: "apps",
        name: "Installed software",
        description: "Apps and programs you can download again. Your documents and each app's settings are still backed up. Turn this off if you do want the apps themselves kept.",
        examples_mac: "the Applications folder, Homebrew packages, Xcode simulators",
        examples_windows: "Program Files, the Windows folder, Store apps, Scoop and Chocolatey packages",
        examples_linux: "Snap and Flatpak apps, Homebrew and Nix packages, AppImage bundles",
        recommended: true,
        patterns: &[],
        mac: &[
            "**/Applications/*.app",
            "**/Applications/Utilities/*.app",
            "**/Applications (Parallels)",
            "**/Library/Developer/CoreSimulator",
            "**/Library/Developer/Xcode/iOS DeviceSupport",
            "**/Library/Developer/Xcode/watchOS DeviceSupport",
            "**/homebrew/Cellar",
            "**/Homebrew/Cellar",
            "**/homebrew/Caskroom",
            "**/Library/Application Support/Steam/steamapps",
            "**/.Trash",
        ],
        windows: &[
            "**/Program Files",
            "**/Program Files (x86)",
            "**/ProgramData/Package Cache",
            "**/Windows.old",
            "**/$WINDOWS.~BT",
            "**/$WinREAgent",
            "**/AppData/Local/Programs",
            "**/AppData/Local/Microsoft/WindowsApps",
            "**/scoop/apps",
            "**/chocolatey/lib",
            "**/MSOCache",
        ],
        linux: &[
            "**/.local/share/flatpak",
            "**/.var/app/*/cache",
            "**/.linuxbrew",
            "**/.nix-profile",
            "**/.nix-defexpr",
            "**/*.AppImage",
            "**/.local/share/Steam/steamapps",
            "**/.steam",
        ],
    },
    FilterSet {
        id: "system",
        name: "System clutter",
        description: "Hidden files the computer makes for itself and re-creates when needed.",
        examples_mac: ".DS_Store, Spotlight and Trash folders",
        examples_windows: "Thumbs.db, desktop.ini, the Recycle Bin, the page file",
        examples_linux: ".directory, Trash folders, lost+found",
        recommended: true,
        patterns: &[
            "**/.DS_Store",
            "**/._*",
            "**/.Spotlight-V100",
            "**/.Trashes",
            "**/.fseventsd",
            "**/.TemporaryItems",
            "**/.DocumentRevisions-V100",
            "**/Thumbs.db",
            "**/ehthumbs.db",
            "**/desktop.ini",
            "**/$RECYCLE.BIN",
            "**/System Volume Information",
            "**/.directory",
            "**/.Trash-*",
            "**/lost+found",
        ],
        // Crash-report folders and File Provider's tombstones are locked to
        // their own program: never readable, so only ever "skipped".
        mac: &["**/.Trash", "**/Library/Application Support/**/Crashpad", "**/Library/Application Support/FileProvider/*/wharf/tombstone"],
        windows: &["**/AppData/**/Crashpad", "**/pagefile.sys", "**/hiberfil.sys", "**/swapfile.sys", "**/DumpStack.log.tmp"],
        linux: &["**/.config/**/Crashpad", "**/.local/share/Trash", "**/.xsession-errors*", "**/.gvfs"],
    },
    FilterSet {
        id: "temporary",
        name: "Temporary and lock files",
        description: "Scratch files programs leave while a document is open. The real document is still backed up.",
        examples_mac: "~$report.docx, *.tmp, *.swp",
        examples_windows: "~$report.docx, *.tmp, the Temp folder",
        examples_linux: ".~lock.budget.ods#, *.tmp, *.swp",
        recommended: true,
        patterns: &["**/~$*", "**/.~lock.*#", "**/*.tmp", "**/*.temp", "**/*.swp", "**/*.swo", "**/.#*"],
        mac: &[],
        windows: &["**/AppData/Local/Temp", "**/AppData/Local/CrashDumps"],
        linux: &[],
    },
    FilterSet {
        id: "downloads",
        name: "Unfinished downloads",
        description: "Partly downloaded files, which are useless until the download completes.",
        examples_mac: "*.crdownload, *.part, *.download",
        examples_windows: "*.crdownload, *.part, *.partial",
        examples_linux: "*.crdownload, *.part, *.aria2",
        recommended: true,
        patterns: &["**/*.crdownload", "**/*.part", "**/*.partial", "**/*.download", "**/*.opdownload", "**/*.!ut", "**/*.aria2"],
        mac: &[],
        windows: &[],
        linux: &[],
    },
    FilterSet {
        id: "caches",
        name: "App caches",
        description: "Copies apps keep to load faster. They rebuild themselves and can be very large.",
        examples_mac: "Library/Caches, browser caches, GPUCache",
        examples_windows: "browser caches, INetCache, GPUCache",
        examples_linux: ".cache, browser caches, thumbnails",
        recommended: true,
        patterns: &[
            "**/GPUCache",
            "**/Code Cache",
            "**/ShaderCache",
            "**/CachedData",
            "**/Service Worker/CacheStorage",
        ],
        mac: &["**/Library/Caches", "**/Library/Saved Application State"],
        windows: &["**/AppData/Local/Microsoft/Windows/INetCache", "**/AppData/Local/Microsoft/Windows/Explorer", "**/AppData/LocalLow/Temp"],
        linux: &["**/.cache", "**/.thumbnails"],
    },
    FilterSet {
        id: "installers",
        name: "Installers",
        description: "Setup files you downloaded to install something. Leave this off if you keep installers you cannot get again.",
        examples_mac: "*.pkg and *.mpkg setup files",
        examples_windows: "*.msi, *.msix and *.appx setup files",
        examples_linux: "*.deb, *.rpm, *.snap and *.flatpak packages",
        recommended: false,
        patterns: &[],
        mac: &["**/*.pkg", "**/*.mpkg"],
        windows: &["**/*.msi", "**/*.msix", "**/*.msixbundle", "**/*.appx", "**/*.appxbundle"],
        linux: &["**/*.deb", "**/*.rpm", "**/*.snap", "**/*.flatpak", "**/*.flatpakref"],
    },
    FilterSet {
        id: "logs",
        name: "Log files",
        description: "Running diaries that programs write. Rarely needed after the fact.",
        examples_mac: "*.log, Library/Logs",
        examples_windows: "*.log, logs folders",
        examples_linux: "*.log, logs folders",
        recommended: false,
        patterns: &["**/*.log", "**/*.log.*", "**/logs"],
        mac: &["**/Library/Logs"],
        windows: &[],
        linux: &[],
    },
    FilterSet {
        id: "virtual-machines",
        name: "Virtual machines and disk images",
        description: "Whole computers and discs stored as single huge files. One small change re-sends a lot.",
        examples_mac: "Parallels, UTM and VMware machines, *.iso",
        examples_windows: "*.vhdx, *.vmdk, *.vdi, *.iso",
        examples_linux: "*.qcow2, *.vmdk, *.vdi, *.iso",
        recommended: false,
        patterns: &["**/*.vmdk", "**/*.vdi", "**/*.qcow2", "**/*.vhd", "**/*.vhdx", "**/*.iso", "**/*.hdd"],
        mac: &["**/*.pvm", "**/*.utm", "**/*.vmwarevm"],
        windows: &[],
        linux: &[],
    },
    FilterSet {
        id: "videos",
        name: "Videos",
        description: "Movie files. Turn this on only if you keep videos elsewhere and are short on space.",
        examples_mac: "*.mp4, *.mov, *.mkv",
        examples_windows: "*.mp4, *.mkv, *.avi, *.wmv",
        examples_linux: "*.mp4, *.mkv, *.webm",
        recommended: false,
        patterns: &["**/*.mp4", "**/*.mov", "**/*.mkv", "**/*.avi", "**/*.m4v", "**/*.wmv", "**/*.webm"],
        mac: &[],
        windows: &[],
        linux: &[],
    },
];

pub fn get(id: &str) -> Option<&'static FilterSet> {
    LIBRARY.iter().find(|f| f.id == id)
}

/// The filters switched on for a brand-new backup.
pub fn recommended() -> Vec<String> {
    LIBRARY.iter().filter(|f| f.recommended).map(|f| f.id.to_string()).collect()
}

/// Every pattern from the named filters (unknown names are ignored).
pub fn patterns(ids: &[String]) -> Vec<&'static str> {
    ids.iter().filter_map(|id| get(id)).flat_map(|f| f.active_patterns()).collect()
}

/// Ready-made rules as the engine wants them. The last one that fits counts.
/// Folders are not of a file type, whatever their name ends in: a "Novel.part"
/// is somebody's work, so rules for a type let folders back in. With such a
/// rule there, everything else has to be let in by name (`**`).
/// (A program, an installer or a virtual machine is often a folder.)
pub fn as_rules(ids: &[String], presets: &[&'static str]) -> Vec<String> {
    let all = patterns(ids).into_iter().chain(presets.iter().copied());
    let types = ids.iter().filter_map(|id| get(id)).filter(|f| f.id != "virtual-machines").flat_map(|f| f.patterns).chain(presets);
    let let_in: Vec<String> = types.filter(|p| p.starts_with("**/*.")).map(|p| format!("{p}/")).collect();
    let_in.first().map(|_| "**".to_string()).into_iter().chain(all.map(|p| format!("!{p}"))).chain(let_in).collect()
}

/// Safari keeps an unfinished download as a folder, `film.mp4.download`.
pub fn unfinished_downloads(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let found = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    found.filter(|p| p.extension().is_some_and(|e| e == "download") && p.join("Info.plist").is_file()).collect()
}

/// A path as a rule that matches that one path and nothing else: the
/// characters rules give a special meaning (`[ ] { } * ?`) are written so
/// they stand for themselves. "Photos [2019]" must not come to mean "Photos 2".
/// A space at the end, too: the engine cuts a bare one off, and "Photos " would
/// come to mean its neighbour "Photos".
pub fn literal(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    let last = path.trim_end_matches(' ').len();
    for (at, c) in path.char_indices() {
        match c {
            c if matches!(c, '[' | ']' | '{' | '}' | '*' | '?' | '\\') || at >= last => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            c => out.push(c),
        }
    }
    out
}

/// A folder or file the person chose, as a rule for that one alone.
pub fn exactly(path: &std::path::Path) -> String {
    let real = crate::autostart::plain(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    let text = real.to_string_lossy();
    // Elsewhere a \ is a letter like any other.
    literal(&if cfg!(windows) { text.replace('\\', "/") } else { text.into_owned() })
}

/// Why a rule (as `normalize` gives it) cannot be used for a backup of these
/// folders, asked of the engine's own matcher. One that cannot be read would
/// stop every backup; one that fits everything would empty them.
pub fn refusal(rule: &str, sources: &[std::path::PathBuf]) -> Option<String> {
    let glob = if rule.starts_with('!') { rule.to_string() } else { format!("!{rule}") };
    let Ok(matcher) = rustic_core::Excludes::default().globs(vec![glob]).as_override() else {
        return Some(format!("`{rule}` is not a rule GBackup can read. A [ or {{ in it needs its closing ] or }}"));
    };
    let elsewhere = [std::path::PathBuf::from("/gbackup")];
    let any = sources.iter().chain(&elsewhere).any(|s| matcher.matched(s.join("q7-no-such-name-5x"), false).is_ignore());
    any.then(|| format!("`{rule}` would leave out everything. Name a folder, a file or a file type"))
}

/// A pattern the user typed. Accepts a plain name ("Old Stuff"), a file type
/// ("*.psd" or ".psd"), or a full pattern, and returns the pattern to store.
pub fn normalize(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with("**/") || s.starts_with('/') || s.contains('\\') && s.contains(':') {
        return Some(s.replace('\\', "/"));
    }
    // ".psd" means the file type.
    // Except the hidden folders and files people know by name (`.config`,
    // `.cache`, `.git`): those are names, and are left out as such.
    const DOT_NAMES: [&str; 16] = [".config", ".cache", ".local", ".ssh", ".git", ".env", ".npm", ".vscode", ".idea", ".gnupg", ".aws", ".docker", ".cargo", ".gradle", ".m2", ".venv"];
    if s.starts_with('.') && !s[1..].contains('.') && !s.contains('/') && s.len() <= 8 && s[1..].chars().all(|c| c.is_ascii_alphanumeric()) && !DOT_NAMES.contains(&s.to_lowercase().as_str()) {
        return Some(format!("**/*{s}"));
    }
    Some(format!("**/{}", s.trim_start_matches("./").trim_end_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_patterns_present() {
        let mut ids: Vec<_> = LIBRARY.iter().map(|f| f.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), LIBRARY.len());
        // Every filter does something on every kind of computer.
        for f in LIBRARY {
            assert!(!f.description.is_empty() && !f.examples_mac.is_empty() && !f.examples_windows.is_empty() && !f.examples_linux.is_empty());
            for os in [f.mac, f.windows, f.linux] {
                assert!(!f.patterns.is_empty() || !os.is_empty(), "{} is empty on one system", f.id);
            }
        }
    }

    #[test]
    fn recommended_never_drops_real_work() {
        // Nothing recommended may skip documents, photos, video or music.
        for f in LIBRARY.iter().filter(|f| f.recommended) {
            for p in f.patterns.iter().chain(f.mac).chain(f.windows).chain(f.linux) {
                for ext in ["docx", "pdf", "jpg", "png", "mp4", "mov", "mp3", "xlsx", "txt", "zip"] {
                    assert!(!p.ends_with(&format!("*.{ext}")), "{} would skip .{ext}", f.id);
                }
            }
        }
    }

    #[test]
    fn a_chosen_folder_is_left_out_and_no_other() {
        let hit = |rule: &str, path: &str| rustic_core::Excludes::default().globs(vec![format!("!{rule}")]).as_override().unwrap().matched(path, true).is_ignore();
        let rule = exactly(std::path::Path::new("/nowhere/Smith, John [2019]"));
        assert!(hit(&rule, "/nowhere/Smith, John [2019]"), "{rule}");
        for other in ["/nowhere/Smith", "/nowhere/John", "/nowhere/Smith, John 2"] {
            assert!(!hit(&rule, other), "{rule} takes {other} too");
        }
        #[cfg(unix)]
        for (chosen, other) in [("/nowhere/Photos ", "/nowhere/Photos"), ("/nowhere/a\\b", "/nowhere/a/b"), ("/nowhere/a\u{a0}  ", "/nowhere/a\u{a0}")] {
            let rule = exactly(std::path::Path::new(chosen));
            assert!(hit(&rule, chosen) && !hit(&rule, other), "{rule:?}");
        }
    }

    #[test]
    fn a_file_type_is_for_files() {
        let rules = rustic_core::Excludes::default().globs(as_rules(&recommended(), crate::config::BUILD_FILE_GLOBS)).as_override().unwrap();
        let out = |path: &str, folder| rules.matched(path, folder).is_ignore();
        for name in ["a.tmp", "a.temp", "a.part", "a.partial", "a.download", "a.pyc"] {
            assert!(out(&format!("/home/sam/{name}"), false) && !out(&format!("/home/sam/{name}"), true), "{name}");
        }
        assert!(out("/home/sam/x/node_modules", true) && out("/home/sam/~$a.docx", false) && !out("/home/sam/a.docx", false) && !out("/home/sam/docs", true));
        assert_eq!(as_rules(&[], &[]), Vec::<String>::new());
    }

    #[test]
    fn a_rule_that_stops_or_empties_backups_is_refused() {
        let home = [std::path::PathBuf::from("/home/sam/docs")];
        for bad in ["*", "Old [draft", "{*}", "[!~]*", "/home/sam/docs/*", "**"] {
            assert!(refusal(&normalize(bad).unwrap(), &home).is_some(), "{bad}");
        }
        for good in ["*.psd", "Old Stuff", "/home/sam/docs/old", "Photos (2019)", "~*"] {
            assert_eq!(refusal(&normalize(good).unwrap(), &home), None);
        }
    }

    #[test]
    fn normalizes_what_people_type() {
        assert_eq!(normalize("*.psd").as_deref(), Some("**/*.psd"));
        assert_eq!(normalize(".psd").as_deref(), Some("**/*.psd"));
        assert_eq!(normalize("Old Stuff").as_deref(), Some("**/Old Stuff"));
        assert_eq!(normalize("Old Stuff/").as_deref(), Some("**/Old Stuff"));
        assert_eq!(normalize("**/secret").as_deref(), Some("**/secret"));
        assert_eq!(normalize("  ").as_deref(), None);
        // A hidden folder name is a name, not a file type.
        assert_eq!(normalize(".obsidian-trash").as_deref(), Some("**/.obsidian-trash"));
    }
}
