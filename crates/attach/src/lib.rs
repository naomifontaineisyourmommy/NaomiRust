//! Files being sent: what they are, how they group into albums, what a chat takes, the
//! photos and thumbnails made of them. Nothing here draws or talks to the server:
//! [`outgoing`] gives `tdr_data::send_files` what to upload.

pub mod list;
pub mod mime;
pub mod photo;
mod prepare;
pub mod restrict;
mod song;
mod video;

pub use list::{AlbumType, FileType, Group, Media, PreparedFile, SendFilesWay};
pub use prepare::{
    PrepareError, default_name, outgoing, png_of_dib, prepare_content, prepare_file,
};
pub use restrict::Refusal;
