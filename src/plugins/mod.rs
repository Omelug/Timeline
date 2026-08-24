pub mod gsmarena_api;
pub mod txt_source;
pub mod yt_comments;

use crate::plugin::SourcePlugin;

pub fn all() -> Vec<Box<dyn SourcePlugin>> {
    vec![
        Box::new(txt_source::TxtPlugin),
        Box::new(yt_comments::YtCommentsPlugin),
        Box::new(gsmarena_api::GsmarenaPlugin),
    ]
}
