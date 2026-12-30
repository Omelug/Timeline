pub mod plugin;
pub mod proxy;
pub mod workers;

pub mod spec_map;
#[path = "../../plugins/txt_source/mod.rs"]
pub mod txt_source;
#[path = "../../plugins/yt_comments/mod.rs"]
pub mod yt_comments;
#[path = "../../plugins/gsmarena_api/mod.rs"]
pub mod gsmarena_api;
#[path = "../../plugins/aukro_phones/mod.rs"]
pub mod aukro_phones;
#[path = "../../plugins/star_plugin/mod.rs"]
pub mod star_plugin;

use crate::plugin::{SourcePlugin, ViewPlugin};

include!(concat!(env!("OUT_DIR"), "/external_plugins_gen.rs"));

pub fn all() -> Vec<Box<dyn SourcePlugin>> {
    let mut v: Vec<Box<dyn SourcePlugin>> = vec![
        Box::new(gsmarena_api::GsmarenaPlugin),
        Box::new(aukro_phones::AurkoPhonesPlugin),
        Box::new(txt_source::TxtPlugin),
        Box::new(yt_comments::YtCommentsPlugin),
    ];
    v.extend(all_external());
    v
}

pub fn all_view_plugins() -> Vec<Box<dyn ViewPlugin>> {
    vec![
        Box::new(star_plugin::StarPlugin),
    ]
}
