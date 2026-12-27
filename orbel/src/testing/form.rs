use axum::body::Bytes;

/// The texts and the files of a `multipart/form-data` body, for [`Client::post_form`](super::Client::post_form).
///
/// ```
/// use orbel::testing::MultipartForm;
///
/// let form = MultipartForm::new().text("name", "Ada").file("avatar", "ada.png", b"\x89PNG\r\n\x1a\n");
/// ```
#[derive(Debug, Clone, Default)]
pub struct MultipartForm(Vec<u8>);

impl MultipartForm {
    /// The type of the body, with what separates its parts.
    pub(super) const MEDIA_TYPE: &str = "multipart/form-data; boundary=orbel-form-boundary";

    /// A form without fields.
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The same form, with a text.
    #[must_use]
    pub fn text(self, name: &str, text: &str) -> Self {
        self.part(&format!("name=\"{name}\""), text.as_bytes())
    }

    /// The same form, with a file that the client names `file_name`.
    #[must_use]
    pub fn file(self, name: &str, file_name: &str, content: &[u8]) -> Self {
        self.part(&format!("name=\"{name}\"; filename=\"{file_name}\""), content)
    }

    fn part(mut self, names: &str, content: &[u8]) -> Self {
        let head = format!("--orbel-form-boundary\r\nContent-Disposition: form-data; {names}\r\n\r\n");
        self.0.extend([head.as_bytes(), content, b"\r\n"].concat());
        self
    }

    /// The whole body.
    pub(super) fn finish(mut self) -> Bytes {
        self.0.extend(b"--orbel-form-boundary--\r\n");
        self.0.into()
    }
}
