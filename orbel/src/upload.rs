//! The files that the clients send, and the folder that keeps them.

mod store;

use std::borrow::Cow;
use std::path::Path;

use infer::MatcherType;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;

pub use store::Uploads;

/// The extensions that a stored file keeps: images, documents, sound, video and archives, never one that a web server
/// could run or a browser could render as a page, such as php, html, svg or xml.
const KEPT: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "bmp", "tif", "tiff", "ico", "pdf", "txt", "csv", "md",
    "json", "rtf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "mp3", "wav", "ogg", "oga",
    "flac", "m4a", "aac", "mp4", "m4v", "mov", "webm", "ogv", "avi", "mkv", "zip", "gz", "tgz", "bz2", "xz", "7z",
    "rar", "tar", "epub",
];

/// The types of an [`Image`].
const IMAGES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

/// A file of a [`Form`](crate::Form), which [`Uploads::store`] keeps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(expecting = "a file")]
pub struct Upload {
    pub(crate) name: String,
    #[serde(with = "serde_bytes")]
    pub(crate) content: Vec<u8>,
}

/// A file whose content is a JPEG, PNG, GIF or WebP image, whatever its name says: `422` otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Upload")]
pub struct Image(pub Upload);

impl Upload {
    /// A file with the name that the client gives it.
    #[must_use]
    pub fn new(name: impl Into<String>, content: impl Into<Vec<u8>>) -> Self {
        Self { name: name.into(), content: content.into() }
    }

    /// The name that the client gave to the file: any text, never a safe path.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The bytes of the file.
    #[must_use]
    pub fn content(&self) -> &[u8] {
        &self.content
    }

    /// The type that the first bytes tell, such as `image/png`, `None` when they tell none. The type that the client
    /// declares is not read.
    #[must_use]
    pub fn media_type(&self) -> Option<&'static str> {
        infer::get(&self.content).map(|kind| kind.mime_type())
    }

    /// The extension of a stored file: that of its content for an image, a sound or a video, and that of its name
    /// otherwise, when it is a safe one.
    fn extension(&self) -> Option<String> {
        let named = Path::new(&self.name).extension().and_then(|extension| extension.to_str());
        let candidates = [self.media_extension().map(str::to_owned), named.map(str::to_ascii_lowercase)];

        candidates.into_iter().flatten().find(|extension| KEPT.contains(&extension.as_str()))
    }

    fn media_extension(&self) -> Option<&'static str> {
        let media = [MatcherType::Image, MatcherType::Audio, MatcherType::Video];
        let kind = infer::get(&self.content).filter(|kind| media.contains(&kind.matcher_type()));

        kind.map(|kind| kind.extension())
    }
}

impl TryFrom<Upload> for Image {
    type Error = &'static str;

    fn try_from(file: Upload) -> Result<Self, Self::Error> {
        let known = file.media_type().is_some_and(|media| IMAGES.contains(&media));

        if known { Ok(Self(file)) } else { Err("it must be a JPEG, PNG, GIF or WebP image") }
    }
}

impl JsonSchema for Upload {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Upload")
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "format": "binary" })
    }
}

impl JsonSchema for Image {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Image")
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "format": "binary", "description": "A JPEG, PNG, GIF or WebP image." })
    }
}
