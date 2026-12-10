//! TermWorker pure logic, free of any UI or runtime: no Tauri, no tokio.
//!
//! Each module mirrors a TypeScript file of the 0.3.x React UI (named in the
//! module's own doc comment) and keeps its behaviour.

pub mod msg;
pub mod netcfg;
pub mod profiles;
pub mod settings;
pub mod sim;
pub mod simstore;
pub mod tftp;
pub mod upload;
