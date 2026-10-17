use std::collections::HashMap;
use std::sync::Mutex;

pub struct LspState {
    pub documents: Mutex<HashMap<String, String>>,
}

impl Default for LspState {
    fn default() -> Self {
        Self {
            documents: Mutex::new(HashMap::new()),
        }
    }
}

impl LspState {
    pub fn new() -> Self {
        Self::default()
    }
}
