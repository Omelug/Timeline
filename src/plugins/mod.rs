pub mod txt_source;

use crate::plugin::SourcePlugin;

pub fn all() -> Vec<Box<dyn SourcePlugin>> {
    vec![Box::new(txt_source::TxtPlugin)]
}
