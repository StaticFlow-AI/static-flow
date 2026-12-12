//! Shared storage policy and stable-row-ID Blob v2 access for embedded tables.

use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use arrow_array::{Array, ArrayRef, LargeBinaryArray, RecordBatch, StructArray, UInt64Array};
use arrow_schema::{DataType, Field, Schema, SchemaRef};
use futures::TryStreamExt;
use lance::dataset::WriteParams;
use lance_file::version::LanceFileVersion;
use lance_table::{feature_flags::MANAGED_BLOBS_META_KEY, io::commit::ManifestNamingScheme};
use lancedb::{
    blob::BlobFile,
    query::{ExecutableQuery, QueryBase, Select},
    table::WriteOptions,
    Connection, Table,
};

pub use crate::encoding::{compressed_utf8_field, low_cardinality_utf8_field};

/// Use the stable file format and stable logical row IDs even for empty tables
/// and overwrites, which otherwise reset the row ID mode.
pub fn write_options() -> WriteOptions {
    WriteOptions {
        lance_write_params: Some(WriteParams {
            data_storage_version: Some(LanceFileVersion::Stable),
            enable_stable_row_ids: true,
            enable_v2_manifest_paths: true,
            ..Default::default()
        }),
    }
}

/// Exact stable file format expected in the manifest of a new table.
pub fn file_version() -> &'static str {
    LanceFileVersion::Stable.resolve().to_manifest_string()
}

/// Whether the table uses the reverse-ordered v2 version listing.
pub fn has_v2_manifest_paths(dataset: &lance::Dataset) -> bool {
    dataset.manifest_location().naming_scheme == ManifestNamingScheme::V2
}

/// Check the manifest of the embedded dataset for stable logical row IDs.
pub async fn table_uses_stable_row_ids(table: &Table) -> Result<bool> {
    let dataset = table
        .dataset()
        .with_context(|| format!("table `{}` has no native dataset", table.name()))?
        .get()
        .await
        .with_context(|| format!("failed to load dataset for `{}`", table.name()))?;
    Ok(dataset.manifest().uses_stable_row_ids())
}

/// Enable independently owned payloads so compaction can reuse existing
/// objects. Only use this for fresh tables after upgrading every maintenance
/// client.
pub fn managed_schema(mut schema: Schema) -> SchemaRef {
    schema
        .metadata
        .insert(MANAGED_BLOBS_META_KEY.into(), "true".into());
    Arc::new(schema)
}

/// Whether a schema has opted into managed blob storage.
pub fn has_managed_blobs(schema: &Schema) -> bool {
    schema
        .metadata()
        .get(MANAGED_BLOBS_META_KEY)
        .is_some_and(|s| s == "true")
}

/// Normal writers must not mix the early fork's blob layout with managed
/// objects. Only the offline reader may open an old table for conversion.
pub async fn require_managed_blob(table: &Table, column: &str) -> Result<()> {
    let schema = table.schema().await?;
    ensure!(
        has_managed_blobs(&schema)
            && schema.field_with_name(column).is_ok_and(lancedb::is_blob)
            && table_uses_stable_row_ids(table).await?,
        "{}.{column} needs managed Blob v2 and stable row IDs. Migrate with sf-cli db \
         rewrite-storage before writing",
        table.name(),
    );
    Ok(())
}

/// Build the logical LanceDB Blob v2 input without copying the payload buffer.
/// A null struct is a missing value, distinct from a valid empty byte string.
pub fn blob_array(payloads: LargeBinaryArray) -> Result<ArrayRef> {
    let field = lancedb::blob("payload", true);
    let DataType::Struct(fields) = field.data_type() else {
        anyhow::bail!("expected a Blob v2 struct")
    };
    let nulls = payloads.nulls().cloned();
    let len = payloads.len();
    let mut arrays: Vec<ArrayRef> = vec![Arc::new(payloads)];
    for child in fields.iter().skip(1) {
        arrays.push(arrow_array::new_null_array(child.data_type(), len));
    }
    Ok(Arc::new(StructArray::try_new(fields.clone(), arrays, nulls)?))
}

/// Create only when the catalog explicitly reports a missing table. Never
/// interpret a read, format or permissions error as an empty database.
pub async fn ensure_table(db: &Connection, name: &str, schema: SchemaRef) -> Result<Table> {
    match db.open_table(name).execute().await {
        Ok(table) => {
            if has_managed_blobs(&schema) {
                for field in schema
                    .fields()
                    .iter()
                    .filter(|field| lancedb::is_blob(field))
                {
                    require_managed_blob(&table, field.name()).await?;
                }
            }
            Ok(table)
        },
        Err(lancedb::Error::TableNotFound {
            ..
        }) => db
            .create_empty_table(name, schema)
            .write_options(write_options())
            .execute()
            .await
            .with_context(|| format!("failed to create table {name}")),
        Err(err) => Err(err).with_context(|| format!("failed to open table {name}")),
    }
}

/// Add all missing optional text fields in one schema transaction.
pub async fn ensure_text_columns(table: &Table, columns: &[&str]) -> Result<()> {
    let schema = table.schema().await?;
    let missing: Vec<_> = columns
        .iter()
        .filter(|column| schema.field_with_name(column).is_err())
        .map(|column| Field::new(*column, DataType::Utf8, true))
        .collect();
    if !missing.is_empty() {
        table
            .add_columns()
            .transform(lancedb::table::NewColumnTransform::AllNulls(Arc::new(Schema::new(missing))))
            .execute()
            .await
            .with_context(|| format!("failed to extend {}", table.name()))?;
    }
    Ok(())
}

/// Resolve metadata and a logical ID together. A physical row address can be
/// invalidated as soon as compaction replaces the fragment.
pub async fn lookup_blob_row(
    table: &Table,
    predicate: String,
    columns: &[&str],
) -> Result<Option<(RecordBatch, u64)>> {
    let mut batches = table
        .query()
        .only_if(predicate)
        .select(Select::columns(columns))
        .with_row_id()
        .limit(1)
        .execute()
        .await?;
    while let Some(batch) = batches.try_next().await? {
        if batch.num_rows() == 0 {
            continue;
        }
        let ids = batch
            .column_by_name("_rowid")
            .and_then(|col| col.as_any().downcast_ref::<UInt64Array>())
            .context("missing logical _rowid for blob lookup")?;
        ensure!(!ids.is_null(0), "null logical _rowid for blob lookup");
        let id = ids.value(0);
        return Ok(Some((batch, id)));
    }
    Ok(None)
}

/// All three StaticFlow payload columns are required. Do not mask a dangling
/// reference or null payload as a not-found API result.
pub async fn open_blob(table: &Table, column: &str, row_id: u64) -> Result<BlobFile> {
    table
        .fetch_blob_files(column, &[row_id])
        .await?
        .pop()
        .flatten()
        .with_context(|| format!("missing {}.{column} for row {row_id}", table.name()))
}

/// Fetch only the requested batch of required payloads. Use the same pinned
/// table for both the scanner producing `batch` and this lookup.
pub async fn fetch_payloads(
    table: &Table,
    column: &str,
    batch: &RecordBatch,
) -> Result<LargeBinaryArray> {
    let ids = batch
        .column_by_name("_rowid")
        .and_then(|array| array.as_any().downcast_ref::<UInt64Array>())
        .context("missing logical row IDs")?;
    ensure!(ids.null_count() == 0, "null logical row ID");
    let payloads = table.fetch_blobs(column, ids.values()).await?;
    ensure!(
        payloads.len() == ids.len() && payloads.null_count() == 0,
        "missing required payload in {}.{column}",
        table.name()
    );
    Ok(payloads)
}

/// Update existing metadata by business ID without materializing omitted blobs.
/// LanceDB's automatic merge may choose a complete row rewrite, including the
/// original image or audio, even when only metadata was supplied. Request
/// Lance's explicit column writer and propagate its precondition failures.
pub async fn update_metadata(table: &Table, changes: RecordBatch) -> Result<()> {
    use lance::dataset::{MergeInsertBuilder, MergeInsertWriteMode, WhenMatched, WhenNotMatched};

    let rows = changes.num_rows() as u64;
    if rows == 0 {
        return Ok(());
    }
    let handle = table
        .dataset()
        .context("metadata patch requires an embedded dataset")?;
    handle.ensure_mutable()?;
    let (updated, stats) = MergeInsertBuilder::try_new(handle.get().await?, vec!["id".into()])?
        .when_matched(WhenMatched::UpdateAll)
        .when_not_matched(WhenNotMatched::DoNothing)
        .write_mode(MergeInsertWriteMode::RewriteColumns)
        .try_build()?
        .execute_batches(vec![changes])
        .await?;
    handle.update(Arc::unwrap_or_clone(updated));
    ensure!(
        stats.num_updated_rows == rows,
        "{} metadata update matched {} of {rows} rows",
        table.name(),
        stats.num_updated_rows
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_input_preserves_nulls_empty_values_and_the_original_buffer() -> Result<()> {
        let payloads = LargeBinaryArray::from(vec![None, Some(&b""[..]), Some(&b"payload"[..])]);
        let original = payloads.value_data().as_ptr();
        let input = blob_array(payloads)?;
        let blobs = input
            .as_any()
            .downcast_ref::<StructArray>()
            .context("Blob v2 struct")?;
        assert!(blobs.is_null(0));
        assert!(blobs.is_valid(1));
        assert!(blobs.is_valid(2));
        let values = blobs
            .column(0)
            .as_any()
            .downcast_ref::<LargeBinaryArray>()
            .context("inline data")?;
        assert!(values.value(1).is_empty());
        assert_eq!(values.value(2), b"payload");
        assert_eq!(values.value_data().as_ptr(), original);
        Ok(())
    }
}
