use std::path::Path;

use anyhow::Result;

pub async fn run(db_path: &Path, batch_size: usize) -> Result<()> {
    super::db_manage::rebuild_table_stable(db_path, "songs", true, batch_size).await
}
