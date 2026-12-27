use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::Request;

use crate::upload::Upload;

/// What a client sent in a form, by the names of the fields.
#[derive(Debug, Default)]
pub(crate) struct Sent {
    pub(crate) texts: Vec<(String, String)>,
    /// The last file of each field.
    pub(crate) files: HashMap<String, Upload>,
}

/// A form that was read before the handler asked for it.
#[derive(Debug, Clone)]
pub(crate) struct SharedForm(Arc<Sent>);

impl Sent {
    /// The form, on its way to the extractor through the extensions of the request.
    pub(crate) fn shared(self) -> SharedForm {
        SharedForm(Arc::new(self))
    }

    /// The form that a middleware has read, once.
    pub(crate) fn taken(request: &mut Request) -> Option<Self> {
        let SharedForm(sent) = request.extensions_mut().remove()?;

        Arc::into_inner(sent)
    }
}

thread_local! {
    /// The files of the form that serde reads right now on this thread, empty the rest of the time.
    ///
    /// Serde carries texts and numbers, never an open file: the type of an input gets the name of the field, and
    /// [`take_file`] its file. A JSON body that gives such a name finds none, so that no client can name a file of the
    /// server.
    static FILES: RefCell<HashMap<String, Upload>> = RefCell::default();
}

/// Deletes the files that the type of the input did not take, even after a panic.
struct Forgotten;

impl Drop for Forgotten {
    fn drop(&mut self) {
        FILES.take();
    }
}

/// Runs `read`, which finds these files with [`take_file`], and gives its result with the fields of those that it left.
pub(super) fn with_files<T>(files: HashMap<String, Upload>, read: impl FnOnce() -> T) -> (T, Vec<String>) {
    FILES.set(files);
    let _forgotten = Forgotten;

    (read(), FILES.with_borrow(|files| files.keys().cloned().collect()))
}

/// The file of a field, once.
pub(crate) fn take_file(field: &str) -> Option<Upload> {
    FILES.with_borrow_mut(|files| files.remove(field))
}
