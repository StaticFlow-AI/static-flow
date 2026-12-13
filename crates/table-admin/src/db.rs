use std::{collections::HashSet, path::Path, sync::Arc};

use anyhow::{Context, Result};
use futures::TryStreamExt;
use rand::{rngs::OsRng, Rng};
use static_flow_lance::{
    arrow_array::{new_null_array, Array, ArrayRef, RecordBatch, StringArray},
    arrow_schema::Schema,
    lance::dataset::ColumnAlteration,
    lancedb::{
        connect,
        index::{Index, IndexConfig, IndexType},
        query::{ExecutableQuery, QueryBase, Select},
        table::{NewColumnTransform, OptimizeAction, OptimizeOptions},
        Connection, Table,
    },
    storage,
};

use crate::schema::{
    build_article_batch, build_image_batch, build_taxonomy_batch, ArticleRecord, ImageRecord,
    TaxonomyRecord,
};

/// Bound both the directory importer and merges issued by other CLI commands.
pub fn image_batch_full(rows: usize, bytes: usize, next: usize) -> bool {
    rows > 0 && (rows >= 32 || bytes.saturating_add(next) > 16 << 20)
}

/// Open the selected local LanceDB directory.
pub async fn connect_db(db_path: &Path) -> Result<Connection> {
    connect(db_path.to_string_lossy().as_ref())
        .execute()
        .await
        .context("failed to connect to LanceDB")
}

/// Open an existing table or create one with the supplied schema.
pub async fn ensure_table(db: &Connection, name: &str, schema: Arc<Schema>) -> Result<Table> {
    let table = storage::ensure_table(db, name, schema.clone()).await?;
    ensure_table_columns(&table, schema.as_ref()).await?;
    Ok(table)
}

async fn ensure_table_columns(table: &Table, expected_schema: &Schema) -> Result<()> {
    let existing_schema = table.schema().await?;
    let mut missing_columns = Vec::new();
    let mut nullable_relaxations = Vec::new();
    for field in expected_schema.fields() {
        match existing_schema.field_with_name(field.name()) {
            Ok(old) if field.is_nullable() && !old.is_nullable() => {
                nullable_relaxations.push(field.name().clone());
            },
            Ok(_) => {},
            Err(_) if field.is_nullable() => missing_columns.push(field.clone()),
            Err(_) => anyhow::bail!(
                "table `{}` missing required non-nullable column `{}`; manual migration needed",
                table.name(),
                field.name()
            ),
        }
    }

    if missing_columns.is_empty() && nullable_relaxations.is_empty() {
        return Ok(());
    }

    if !nullable_relaxations.is_empty() {
        tracing::info!(
            "Auto-migrating table `{}` by relaxing nullability for columns: {}",
            table.name(),
            nullable_relaxations.join(", ")
        );
        let alterations = nullable_relaxations
            .iter()
            .map(|name| ColumnAlteration::new(name.clone()).set_nullable(true))
            .collect::<Vec<_>>();
        table.alter_columns(&alterations).await.with_context(|| {
            format!("failed to relax nullable columns on table `{}`", table.name())
        })?;
    }

    if !missing_columns.is_empty() {
        let preview = missing_columns
            .iter()
            .map(|field| field.name().as_str())
            .collect::<Vec<_>>()
            .join(", ");
        tracing::info!(
            "Auto-migrating table `{}` by adding missing nullable columns: {}",
            table.name(),
            preview
        );

        table
            .add_columns()
            .transform(NewColumnTransform::AllNulls(Arc::new(Schema::new(missing_columns))))
            .execute()
            .await
            .with_context(|| {
                format!("failed to add missing columns to table `{}`", table.name())
            })?;
    }

    Ok(())
}

/// Check for a full-text index on the requested column.
pub fn has_fts_index(indices: &[IndexConfig], column: &str) -> bool {
    indices
        .iter()
        .any(|index| index.columns == [column] && index.index_type == IndexType::FTS)
}

/// Check for a scalar index on the requested column.
pub fn has_scalar_index(indices: &[IndexConfig], column: &str) -> bool {
    indices.iter().any(|index| {
        index.columns == [column]
            && matches!(
                index.index_type,
                IndexType::BTree | IndexType::Bitmap | IndexType::LabelList | IndexType::ZoneMap
            )
    })
}

/// Check for a vector index on the requested column.
pub fn has_vector_index(indices: &[IndexConfig], column: &str) -> bool {
    indices.iter().any(|index| {
        index.columns == [column]
            && matches!(
                index.index_type,
                IndexType::IvfFlat
                    | IndexType::IvfSq
                    | IndexType::IvfPq
                    | IndexType::IvfRq
                    | IndexType::IvfHnswFlat
                    | IndexType::IvfHnswPq
                    | IndexType::IvfHnswSq
            )
    })
}

/// Create the missing full-text index for one column.
pub async fn ensure_fts_index(table: &Table, column: &str) -> Result<()> {
    if !has_fts_index(&table.list_indices().await?, column) {
        table
            .create_index(&[column], Index::FTS(Default::default()))
            .execute()
            .await?;
    }
    Ok(())
}

/// Create the missing vector index for one column.
pub async fn ensure_vector_index(table: &Table, column: &str) -> Result<()> {
    if has_vector_index(&table.list_indices().await?, column) {
        return Ok(());
    }
    let row_count = table
        .count_rows(Some(format!("{column} IS NOT NULL")))
        .await?;
    if row_count != 0 {
        // Keep the original vectors. IVF_FLAT has no PQ codebook to train,
        // so a small bilingual catalog can be indexed without quantization
        // loss. Let Lance size the partitions as the collection grows.
        table
            .create_index(&[column], Index::IvfFlat(Default::default()))
            .execute()
            .await?;
    }
    Ok(())
}

/// Create the missing scalar index for one column.
pub async fn ensure_scalar_index(table: &Table, column: &str) -> Result<()> {
    if !has_scalar_index(&table.list_indices().await?, column) {
        table.create_index(&[column], Index::Auto).execute().await?;
    }
    Ok(())
}

/// Include new fragments in the table’s existing indexes.
pub async fn optimize_table_indexes(table: &Table) -> Result<()> {
    let _ = table
        .optimize(OptimizeAction::Index(OptimizeOptions::default()))
        .await?;
    Ok(())
}

/// Merge article rows by application ID.
pub async fn upsert_articles(table: &Table, records: &[ArticleRecord]) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let batch = align_batch_to_table_schema(table, build_article_batch(records)?).await?;

    let mut merge = table.merge_insert(&["id"]);
    merge.when_matched_update_all(None);
    merge.when_not_matched_insert_all();
    merge.execute(batch).await?;
    Ok(())
}

/// Merge images by application ID in bounded batches.
pub async fn upsert_images(table: &Table, records: &[ImageRecord]) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }

    storage::require_managed_blob(table, "data").await?;
    // Keep the first occurrence of each business key across the entire write.
    // Bound each merge by both row count and original payload bytes.
    let mut seen = HashSet::new();
    let mut batch = Vec::new();
    let mut bytes = 0;
    for record in records {
        if !seen.insert(record.id.as_str()) {
            continue;
        }
        if image_batch_full(batch.len(), bytes, record.data.len()) {
            merge_images(table, &batch).await?;
            batch.clear();
            bytes = 0;
        }
        batch.push(record);
        bytes += record.data.len();
    }
    merge_images(table, &batch).await
}

async fn merge_images(table: &Table, records: &[&ImageRecord]) -> Result<()> {
    let batch = align_batch_to_table_schema(table, build_image_batch(records)?).await?;
    let mut merge = table.merge_insert(&["id"]);
    merge.when_matched_update_all(None);
    merge.when_not_matched_insert_all();
    merge.execute(batch).await?;
    Ok(())
}

/// Merge category or tag records by application ID.
pub async fn upsert_taxonomies(table: &Table, records: &[TaxonomyRecord]) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }

    // Deduplicate by id to prevent merge_insert ambiguity errors.
    let mut seen = std::collections::HashSet::new();
    let deduped: Vec<_> = records.iter().filter(|r| seen.insert(&r.id)).collect();
    let deduped_refs: Vec<TaxonomyRecord> = deduped.into_iter().cloned().collect();

    let batch = align_batch_to_table_schema(table, build_taxonomy_batch(&deduped_refs)?).await?;

    let mut merge = table.merge_insert(&["id"]);
    merge.when_matched_update_all(None);
    merge.when_not_matched_insert_all();
    merge.execute(batch).await?;
    Ok(())
}

async fn align_batch_to_table_schema(table: &Table, batch: RecordBatch) -> Result<RecordBatch> {
    let table_schema = table.schema().await?;
    let source_schema = batch.schema();
    let mut fields = Vec::with_capacity(table_schema.fields().len());
    let mut arrays: Vec<ArrayRef> = Vec::with_capacity(table_schema.fields().len());

    for target_field in table_schema.fields() {
        if let Some((idx, source_field)) = source_schema.column_with_name(target_field.name()) {
            fields.push(source_field.clone());
            arrays.push(batch.column(idx).clone());
            continue;
        }

        if !target_field.is_nullable() {
            anyhow::bail!(
                "batch is missing required non-nullable column `{}` for table `{}`",
                target_field.name(),
                table.name()
            );
        }

        fields.push(target_field.as_ref().clone());
        arrays.push(new_null_array(target_field.data_type(), batch.num_rows()));
    }

    Ok(RecordBatch::try_new(
        Arc::new(Schema::new_with_metadata(fields, source_schema.metadata.clone())),
        arrays,
    )?)
}

/// Filename prefix for dedicated fallback cover images.
pub const FALLBACK_COVER_PREFIX: &str = "cover-default-";

/// Two-tier fallback for articles without a featured image.
///
/// Tier 1: images whose filename starts with [`FALLBACK_COVER_PREFIX`].
/// Tier 2: `featured_image` values from existing articles.
pub async fn query_fallback_cover(
    images_table: &Table,
    articles_table: &Table,
) -> Result<Option<String>> {
    // Tier 1: dedicated fallback covers
    let filter = format!("filename LIKE '{FALLBACK_COVER_PREFIX}%'");
    let batches = images_table
        .query()
        .only_if(filter)
        .select(Select::columns(&["id"]))
        .execute()
        .await?
        .try_collect::<Vec<_>>()
        .await?;

    let mut candidates: Vec<String> = Vec::new();
    for batch in &batches {
        if let Some(arr) = batch
            .column_by_name("id")
            .and_then(|col| col.as_any().downcast_ref::<StringArray>())
        {
            for i in 0..arr.len() {
                if !arr.is_null(i) {
                    candidates.push(format!("images/{}", arr.value(i)));
                }
            }
        }
    }

    if !candidates.is_empty() {
        let pick = pick_random_cover(&candidates);
        tracing::info!("Fallback cover (dedicated): {pick}");
        return Ok(Some(pick));
    }

    // Tier 2: reuse existing article covers
    let batches = articles_table
        .query()
        .only_if("featured_image IS NOT NULL")
        .select(Select::columns(&["featured_image"]))
        .execute()
        .await?
        .try_collect::<Vec<_>>()
        .await?;

    let mut candidates: Vec<String> = Vec::new();
    for batch in &batches {
        if let Some(arr) = batch
            .column_by_name("featured_image")
            .and_then(|col| col.as_any().downcast_ref::<StringArray>())
        {
            for i in 0..arr.len() {
                if !arr.is_null(i) {
                    let val = arr.value(i);
                    if !val.is_empty() {
                        candidates.push(val.to_string());
                    }
                }
            }
        }
    }

    if !candidates.is_empty() {
        let pick = pick_random_cover(&candidates);
        tracing::info!("Fallback cover (existing article): {pick}");
        return Ok(Some(pick));
    }

    tracing::debug!("No fallback cover image available");
    Ok(None)
}

fn pick_random_cover(candidates: &[String]) -> String {
    let mut rng = OsRng;
    let index = rng.gen_range(0..candidates.len());
    candidates[index].clone()
}
