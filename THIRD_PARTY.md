# Third-party software

GBackup is built with open-source libraries, used under their own licences. The main ones:

| Library | What it does here | Licence |
|---|---|---|
| [rustic_core](https://github.com/rustic-rs/rustic_core), rustic_backend | Reads and writes the restic repository format | MIT or Apache-2.0 |
| [OpenDAL](https://github.com/apache/opendal) | Storage services (S3, SFTP, WebDAV and others) | Apache-2.0 |
| [egui / eframe](https://github.com/emilk/egui) | The app window | MIT or Apache-2.0 |
| [tray-icon](https://github.com/tauri-apps/tray-icon) | Menu bar and system tray icon | MIT or Apache-2.0 |
| [egui-phosphor](https://github.com/amPerl/egui-phosphor) and [Phosphor Icons](https://phosphoricons.com) | Icons | MIT |
| [rfd](https://github.com/PolyMeilex/rfd) | File and folder choosers | MIT |
| [keyring](https://github.com/open-source-cooperative/keyring-rs) | Operating system keychain | MIT or Apache-2.0 |
| [clap](https://github.com/clap-rs/clap) | Command line parsing | MIT or Apache-2.0 |

The complete list, with exact versions, is in `Cargo.lock`. Each library's licence text ships with its source on crates.io.
