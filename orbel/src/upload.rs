//! The files that the clients send, and the folder that keeps them.

mod store;

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use infer::MatcherType;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::{NamedTempFile, TempPath};

use crate::input::take_file;

pub use store::Uploads;

/// The extensions that a stored file keeps: images, documents, sound, video and archives, never one that a web server
/// could run or a browser could render as a page, such as php, html, svg or xml.
const KEPT: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "bmp", "tif", "tiff", "ico", "pdf", "txt", "csv", "md",
    "json", "rtf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "mp3", "wav", "ogg", "oga",
    "flac", "m4a", "aac", "mp4", "m4v", "mov", "webm", "ogv", "avi", "mkv", "zip", "gz", "tgz", "bz2", "xz", "7z",
    "rar", "tar", "epub",
];

/// How much of the start of a file tells its type.
const KIND_BYTES: u64 = 8192;

/// The types of an [`Image`].
const IMAGES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

/// A file of a [`Form`](crate::Form), which [`Uploads::store`] keeps.
///
/// It is on the disk, in the temporary folder of the system (`TMPDIR`), until it is dropped: a large file takes no
/// memory.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Reference")]
pub struct Upload {
    name: String,
    file: TempPath,
    size: u64,
    /// What the first bytes tell.
    kind: Option<infer::Type>,
}

/// What serde carries in the place of a file: the field of the form that has it.
#[derive(Deserialize)]
#[serde(expecting = "a file")]
struct Reference {
    file: String,
}

/// A file whose content is a JPEG, PNG, GIF or WebP image, whatever its name says: `422` otherwise.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Upload")]
pub struct Image(pub Upload);

impl Upload {
    /// A file with the name that the client gives it.
    ///
    /// # Errors
    ///
    /// When the temporary file cannot be written.
    pub fn new(name: impl Into<String>, content: impl AsRef<[u8]>) -> io::Result<Self> {
        let mut file = NamedTempFile::new()?;
        file.write_all(content.as_ref())?;

        Self::received(name.into(), file.into_temp_path())
    }

    /// The file that a client sent, once it is whole.
    pub(crate) fn received(name: String, file: TempPath) -> io::Result<Self> {
        let mut start = Vec::new();
        File::open(&file)?.take(KIND_BYTES).read_to_end(&mut start)?;

        Ok(Self { name, size: file.metadata()?.len(), kind: infer::get(&start), file })
    }

    /// The value of a form for the file of this field.
    pub(crate) fn reference(field: &str) -> Value {
        json!({ "file": field })
    }

    /// The name that the client gave to the file: any text, never a safe path.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How many bytes the file has.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// The bytes of the file, read into the memory.
    ///
    /// # Errors
    ///
    /// When the temporary file cannot be read.
    pub async fn content(&self) -> io::Result<Vec<u8>> {
        tokio::fs::read(&self.file).await
    }

    /// The type that the first bytes tell, such as `image/png`, `None` when they tell none. The type that the client
    /// declares is not read.
    #[must_use]
    pub fn media_type(&self) -> Option<&'static str> {
        self.kind.map(|kind| kind.mime_type())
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
        let kind = self.kind.filter(|kind| media.contains(&kind.matcher_type()));

        kind.map(|kind| kind.extension())
    }
}

impl TryFrom<Reference> for Upload {
    type Error = &'static str;

    fn try_from(sent: Reference) -> Result<Self, Self::Error> {
        take_file(&sent.file).ok_or("it must be a file of a form")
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
