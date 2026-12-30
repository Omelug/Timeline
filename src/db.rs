use std::path::Path;

use bonsaidb::{
    core::schema::Schema,
    local::{
        Database,
        config::{Builder, StorageConfiguration},
    },
};

use crate::model::*;

#[derive(Debug, Schema)]
#[schema(name = "timeline", collections = [
    TagDoc, EventDoc, ConnectionTypeDoc, ConnectionDoc, SourceDoc, SavedViewDoc
])]
pub struct TimelineSchema;

pub fn open_at(path: &Path) -> Result<Database, bonsaidb::local::Error> {
    Database::open::<TimelineSchema>(StorageConfiguration::new(path))
}
