use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("\"{0}\" is already being worked on by another GBackup window or command. Try again when that has finished")]
    Busy(String),
    #[error("no backup plan named \"{0}\"")]
    PlanNotFound(String),
    #[error("a backup plan named \"{0}\" already exists")]
    PlanExists(String),
    #[error("no password stored for plan \"{0}\" (set GBACKUP_PASSWORD or run `gbackup plan password {0}`)")]
    NoPassword(String),
    #[error("stopped. Nothing already sent is lost, and the next backup picks up from here")]
    Stopped,
    #[error("{0}")]
    Invalid(String),
    #[error("not enough free space: need about {}, only {} free at {path}", crate::human::bytes(*needed), crate::human::bytes(*free))]
    NotEnoughSpace { needed: u64, free: u64, path: String },
    #[error("backup failed after {attempts} attempts: {last}")]
    RetriesExhausted { attempts: u32, last: String },
    #[error("the restore did not finish: {0}")]
    Unfinished(String),
    #[error("backup engine: {0}")]
    Engine(String),
    #[error("keychain: {0}")]
    Keychain(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("config: {0}")]
    Config(String),
}

pub type Result<T> = std::result::Result<T, Error>;

