//! Files a game asks for by name. (Textures, shaders and levels have their own loaders.)
//!
//! ```ignore
//! engine.assets.load("models/village.glb");              // in `new`
//! if !engine.loaded() { return }                         // in `update`
//! let village = Models::read(engine.assets.get("models/village.glb").unwrap(), Colors::Screen)?;
//! ```

use crate::ecs::FxMap;
use crate::host;

#[derive(Default)]
pub struct Assets {
    files: FxMap<String, Vec<u8>>,
    waiting: Vec<String>,
    /// Files that came in since the last frame: just loaded, or saved again while the game runs.
    pub arrived: Vec<String>,
    incoming: Vec<String>,
}

impl Assets {
    /// Ask for a file. Asking again fetches it again.
    pub fn load(&mut self, path: &str) {
        if !self.waiting.iter().any(|w| w == path) {
            self.waiting.push(path.to_string());
        }
        host::request_asset(path.as_ptr(), path.len());
    }
    /// The file's bytes, once it is here.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|f| &f[..])
    }
    /// Free a file's memory once it has been read.
    pub fn drop(&mut self, path: &str) {
        self.files.remove(path);
    }
    /// Has everything asked for arrived? A file that doesn't exist never does.
    pub fn loaded(&self) -> bool {
        self.waiting.is_empty()
    }
    pub(crate) fn deliver(&mut self, path: &str, data: &[u8]) {
        self.waiting.retain(|w| w != path);
        self.files.insert(path.to_string(), data.to_vec());
        self.incoming.push(path.to_string());
    }
    pub(crate) fn next_frame(&mut self) {
        self.arrived = std::mem::take(&mut self.incoming);
    }
}
