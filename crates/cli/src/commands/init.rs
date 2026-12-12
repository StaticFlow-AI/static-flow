use std::path::Path;

use anyhow::Result;
use static_flow_store::interactive_store::InteractivePageStore;

use super::db_manage::ensure_policy_indexes;
use crate::{
    db::{connect_db, ensure_table},
    schema::{article_schema, image_schema, taxonomy_schema},
};

pub async fn run(db_path: &Path) -> Result<()> {
    let db = connect_db(db_path).await?;
    for (name, schema) in [
        ("articles", article_schema()),
        ("images", image_schema()),
        ("taxonomies", taxonomy_schema()),
    ] {
        let table = ensure_table(&db, name, schema).await?;
        ensure_policy_indexes(&table).await?;
    }
    InteractivePageStore::connect(&db_path.to_string_lossy()).await?;
    for name in ["interactive_pages", "interactive_page_locales", "interactive_assets"] {
        let table = db.open_table(name).execute().await?;
        ensure_policy_indexes(&table).await?;
    }
    tracing::info!("LanceDB initialized at {}", db_path.display());
    Ok(())
}
