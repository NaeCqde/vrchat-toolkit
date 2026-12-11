//! One module per subcommand.

pub mod avatar;
pub mod avatar_id;
pub mod map;
pub mod package;
pub mod restore;
pub mod set_avatar_id;
pub mod stats;
#[cfg(feature = "viewer")]
pub mod view;
