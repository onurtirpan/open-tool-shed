use std::path::PathBuf;
use std::sync::Mutex;

use ots_core::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Values {
    /// Where results go. `None` means next to the original.
    pub out_dir: Option<PathBuf>,
    /// The question about assistants was answered. It is only asked once.
    pub assistants_asked: bool,
}

pub struct Settings {
    file: PathBuf,
    values: Mutex<Values>,
}

impl Settings {
    /// A missing or damaged file means default settings, never a failed start.
    pub fn load(file: PathBuf) -> Self {
        let values = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { file, values: Mutex::new(values) }
    }

    pub fn get(&self) -> Values {
        self.values.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, values: Values) -> Result<()> {
        // Written next to the old file and then swapped in, so a power cut can't leave half a file.
        let fresh = self.file.with_extension("new");
        std::fs::write(&fresh, serde_json::to_vec_pretty(&values).expect("settings are plain data"))?;
        std::fs::rename(&fresh, &self.file)?;
        *self.values.lock().unwrap_or_else(|e| e.into_inner()) = values;
        Ok(())
    }
}
