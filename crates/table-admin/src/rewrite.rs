//! Copy a pinned, live-row snapshot to an independent database. The source
//! scanner and the destination verifier deliberately resolve blobs differently.
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{ensure, Context, Result};
use futures::{stream::BoxStream, StreamExt, TryStreamExt};
use static_flow_lance::{
    arrow_array::{self, Array, RecordBatch, StructArray, UInt64Array},
    arrow_schema::{DataType, Schema, SchemaRef},
    lance::{dataset::BlobV2BatchRewritePlan, io::RecordBatchStream},
    lancedb::{
        self,
        arrow::{SendableRecordBatchStream, SimpleRecordBatchStream},
        index::{Index, IndexType},
        Connection, Table,
    },
    storage::{self, table_uses_stable_row_ids},
};

use super::{
    align_batch_to_schema, ensure_policy_indexes, managed_table_target_schema, open_table,
    schema_requires_blob_v2_storage, table_policy, validate_table_layout,
};
use crate::db::{connect_db, has_fts_index, has_scalar_index, has_vector_index};

/// Retain application columns (including extensions unknown to this build).
/// Update encoding metadata only. Never project a legacy table down to the
/// columns the current application happens to know.
pub(super) fn target_schema(name: &str, source: &Schema) -> Result<SchemaRef> {
    let payload = match name {
        "images" => Some("data"),
        "interactive_assets" | "video_assets" => Some("bytes"),
        "songs" => Some("audio_data"),
        _ => None,
    };
    if let Some(column) = payload {
        let field = source.field_with_name(column)?;
        ensure!(
            lancedb::is_blob(field)
                || matches!(field.data_type(), DataType::Binary | DataType::LargeBinary),
            "unexpected payload type for {name}.{column}"
        );
    }
    let canonical = managed_table_target_schema(name);
    let mut fields = Vec::with_capacity(source.fields().len());
    for field in source.fields() {
        if name == "images" && field.name() == "thumbnail" {
            ensure!(
                matches!(field.data_type(), DataType::Binary | DataType::LargeBinary),
                "images.thumbnail must be a binary column"
            );
            fields.push(field.as_ref().clone().with_data_type(DataType::Binary));
            continue;
        }
        if Some(field.name().as_str()) == payload || lancedb::is_blob(field) {
            let mut blob = lancedb::blob(field.name(), field.is_nullable());
            for (key, value) in field.metadata() {
                blob.metadata_mut()
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            fields.push(blob);
            continue;
        }
        let mut field = field.as_ref().clone();
        if let Some(layout) = canonical
            .as_ref()
            .and_then(|schema| schema.field_with_name(field.name()).ok())
        {
            field.metadata_mut().extend(layout.metadata().clone());
        }
        fields.push(field);
    }
    let schema = Schema::new_with_metadata(fields, source.metadata().clone());
    Ok(if schema_requires_blob_v2_storage(&schema) {
        storage::managed_schema(schema)
    } else {
        Arc::new(schema)
    })
}

fn batch_rows(table: &Table, schema: &Schema, limit: usize) -> Result<usize> {
    ensure!((1..=u32::MAX as usize).contains(&limit), "invalid batch size {limit}");
    // A scan byte limit bounds descriptors, not the payloads they point at.
    Ok(match table.name() {
        "video_assets" => 1,
        "songs" => limit.min(4),
        _ if schema_requires_blob_v2_storage(schema) => limit.min(32),
        _ => limit,
    })
}

async fn source_batches(
    table: &Table,
    schema: SchemaRef,
    limit: usize,
) -> Result<BoxStream<'static, Result<RecordBatch>>> {
    let dataset = table
        .dataset()
        .context("local dataset required")?
        .get()
        .await?;
    let mut scan = dataset.scan();
    scan.scan_in_order(true)
        .batch_size(batch_rows(table, &schema, limit)?)
        .batch_size_bytes(8 << 20)
        .batch_readahead(1)
        .fragment_readahead(1);
    let blobs = schema_requires_blob_v2_storage(&schema);
    if blobs {
        scan.with_row_address();
    }
    let batches = scan.try_into_stream().await?;
    // Like Dataset::scan_blobs_as_logical, but bound the number of audio files
    // materialized together. Physical addresses never cross a snapshot
    // boundary.
    let plan = if blobs {
        Some(Arc::new(BlobV2BatchRewritePlan::try_new(
            dataset.schema(),
            batches.schema().as_ref(),
            false,
            false,
        )?))
    } else {
        None
    };
    Ok(batches
        .then(move |batch| {
            let (dataset, plan, schema) = (dataset.clone(), plan.clone(), schema.clone());
            async move {
                let batch = batch?;
                let batch = if let Some(plan) = plan {
                    plan.transform_batch(&dataset, batch).await?
                } else {
                    batch
                };
                let batch = align_batch_to_schema(schema.clone(), batch)?;
                for (field, array) in schema.fields().iter().zip(batch.columns()) {
                    if lancedb::is_blob(field) {
                        let data = array
                            .as_any()
                            .downcast_ref::<StructArray>()
                            .context("expected logical blob")?;
                        let uris = data
                            .column_by_name("uri")
                            .context("missing blob URI field")?;
                        ensure!(
                            uris.null_count() == uris.len(),
                            "external payload in {} cannot be retired safely",
                            field.name()
                        );
                    }
                }
                Ok(batch)
            }
        })
        .boxed())
}

type Batches = BoxStream<'static, Result<RecordBatch>>;

fn write_stream(stream: Batches, schema: &SchemaRef) -> SendableRecordBatchStream {
    let stream = stream.map_err(|err| lancedb::Error::Runtime {
        message: format!("{err:#}"),
    });
    Box::pin(SimpleRecordBatchStream::new(stream, schema.clone()))
}

pub(super) async fn rebuild_table_into_temp_db(
    table: &Table,
    schema: &SchemaRef,
    destination: &Path,
    name: &str,
    limit: usize,
) -> Result<()> {
    let db = connect_db(destination).await?;
    let data = write_stream(source_batches(table, schema.clone(), limit).await?, schema);
    // One writer, one committed version. A scan batch is not a fragment.
    db.create_table(name, data)
        .write_options(storage::write_options())
        .execute()
        .await
        .with_context(|| format!("failed to write table {name}"))?;
    Ok(())
}

/// Read all normal fields plus logical IDs in order, then resolve the blobs via
/// the same public LanceDB API the backend uses. IDs may be reassigned by a
/// fresh dataset, but every ID must be unique and identify the correct payload.
async fn destination_batches(
    table: &Table,
    schema: SchemaRef,
    limit: usize,
) -> Result<BoxStream<'static, Result<(RecordBatch, UInt64Array)>>> {
    let dataset = table
        .dataset()
        .context("local dataset required")?
        .get()
        .await?;
    let columns = schema
        .fields()
        .iter()
        .filter(|f| !lancedb::is_blob(f))
        .map(|f| f.name().as_str())
        .collect::<Vec<_>>();
    let mut scan = dataset.scan();
    scan.project(&columns)?
        .with_row_id()
        .scan_in_order(true)
        .batch_size(batch_rows(table, &schema, limit)?)
        .batch_size_bytes(8 << 20)
        .batch_readahead(1)
        .fragment_readahead(1);
    let table = table.clone();
    Ok(scan
        .try_into_stream()
        .await?
        .then(move |batch| {
            let (table, schema) = (table.clone(), schema.clone());
            async move {
                let batch = batch?;
                let ids = batch
                    .column_by_name("_rowid")
                    .and_then(|a| a.as_any().downcast_ref::<UInt64Array>())
                    .context("missing logical row IDs")?;
                ensure!(ids.null_count() == 0, "null logical row ID");
                let mut arrays = Vec::with_capacity(schema.fields().len());
                for field in schema.fields() {
                    let name = field.name();
                    arrays.push(if lancedb::is_blob(field) {
                        storage::blob_array(table.fetch_blobs(name, ids.values()).await?)?
                    } else {
                        batch
                            .column_by_name(name)
                            .with_context(|| format!("missing column {name}"))?
                            .clone()
                    });
                }
                Ok((RecordBatch::try_new(schema, arrays)?, ids.clone()))
            }
        })
        .boxed())
}

/// The prefix must match exactly, including nulls, byte payloads and row order.
/// Hand the unconsumed portion of the same pinned stream to the caller.
async fn compare_prefix(
    source: &Table,
    target: &Table,
    schema: &SchemaRef,
    limit: usize,
) -> Result<(u64, Batches)> {
    let name = target.name();
    let mut expected = source_batches(source, schema.clone(), limit).await?;
    let mut actual = destination_batches(target, schema.clone(), limit).await?;
    let mut remainder = RecordBatch::new_empty(schema.clone());
    let mut seen = HashSet::new();
    let mut offset = 0;
    let mut payload_bytes = 0u64;
    while let Some((batch, ids)) = actual.try_next().await? {
        for &id in ids.values() {
            ensure!(seen.insert(id), "duplicate stable row ID {id} in {name}");
        }
        let mut start = 0;
        while start < batch.num_rows() {
            while remainder.num_rows() == 0 {
                remainder = expected
                    .try_next()
                    .await?
                    .context("destination has extra rows")?;
            }
            let count = remainder.num_rows().min(batch.num_rows() - start);
            let left = remainder.slice(0, count);
            let right = batch.slice(start, count);
            for (index, field) in schema.fields().iter().enumerate() {
                let column = right.column(index);
                ensure!(
                    left.column(index) == column,
                    "{name}.{} differs in rows {offset}..{}",
                    field.name(),
                    offset + count
                );
                if lancedb::is_blob(field) {
                    let data = column
                        .as_any()
                        .downcast_ref::<StructArray>()
                        .context("invalid blob")?
                        .column_by_name("data")
                        .context("missing blob data")?;
                    let data = data
                        .as_any()
                        .downcast_ref::<arrow_array::LargeBinaryArray>()
                        .context("invalid payload")?;
                    payload_bytes += data.iter().flatten().map(|b| b.len() as u64).sum::<u64>();
                }
            }
            remainder = remainder.slice(count, remainder.num_rows() - count);
            start += count;
            offset += count;
        }
    }
    ensure!(offset == target.count_rows(None).await?, "{name} truncated after {offset} rows");
    let tail = futures::stream::iter([Ok(remainder)])
        .chain(expected)
        .try_filter(|batch| futures::future::ready(batch.num_rows() != 0))
        .boxed();
    Ok((payload_bytes, tail))
}

/// Drain append-only analytics after switching traffic. An update, deletion,
/// reordering or independent destination write must never be merged by
/// guesswork.
pub async fn catch_up_behavior_events(db_path: &Path, destination: &Path) -> Result<()> {
    const NAME: &str = "api_behavior_events";
    const BATCH: usize = 4096;
    let root = db_path.canonicalize()?;
    let dest = destination_path(&root, destination, true)?;
    let source = connect_db(&root).await?;
    let target = connect_db(&dest).await?;
    let _guards = super::acquire_rebuild_guards(&dest, NAME).await?;
    let snapshot = open_table(&source, NAME).await?.checkout_current().await?;
    let written = open_table(&target, NAME).await?;
    let pinned = written.checkout_current().await?;
    let schema = target_schema(NAME, snapshot.schema().await?.as_ref())?;
    validate_table_layout(&pinned, &schema, "destination").await?;
    ensure!(
        table_uses_stable_row_ids(&pinned).await?
            && schema.fields().len() == pinned.schema().await?.fields().len(),
        "inconsistent destination layout"
    );
    let count = snapshot.count_rows(None).await?;
    let existing = pinned.count_rows(None).await?;
    ensure!(existing <= count, "destination has independent events");
    if existing < count {
        let (_, tail) = compare_prefix(&snapshot, &pinned, &schema, BATCH).await?;
        check_version(&source, NAME, snapshot.version().await?).await?;
        check_version(&target, NAME, pinned.version().await?).await?;
        written.add(write_stream(tail, &schema)).execute().await?;
        tracing::info!("Copied {} additional events", count - existing);
    }
    crate::db::optimize_table_indexes(&written).await?;
    verify(&snapshot, &written, &schema, BATCH).await?;
    check_version(&source, NAME, snapshot.version().await?).await?;
    check_version(&target, NAME, written.version().await?).await
}

pub(super) async fn verify(
    source: &Table,
    target: &Table,
    schema: &SchemaRef,
    limit: usize,
) -> Result<()> {
    let target = target.checkout_current().await?;
    let name = target.name();
    validate_table_layout(&target, schema, "destination").await?;
    let actual = target.schema().await?;
    ensure!(actual.fields().len() == schema.fields().len(), "{name} column count changed");
    for (key, value) in schema.metadata() {
        ensure!(
            actual.metadata().get(key) == Some(value),
            "{name} schema metadata changed for {key}"
        );
    }
    ensure!(table_uses_stable_row_ids(&target).await?, "{name} requires stable row IDs");
    let rows = source.count_rows(None).await?;
    ensure!(target.count_rows(None).await? == rows, "{name} row count changed");
    target
        .dataset()
        .context("local dataset required")?
        .get()
        .await?
        .validate()
        .await?;
    let (payload_bytes, mut tail) = compare_prefix(source, &target, schema, limit).await?;
    ensure!(tail.try_next().await?.is_none(), "{name} has missing rows");
    let indexes = target.list_indices().await?;
    for index in source.list_indices().await? {
        ensure!(
            indexes.iter().any(|i| {
                i.name == index.name
                    && i.columns == index.columns
                    && i.index_type == index.index_type
            }),
            "missing {} index {} on {name}.{:?}",
            index.index_type,
            index.name,
            index.columns
        );
        if matches!(index.index_type, IndexType::IvfFlat | IndexType::IvfPq | IndexType::IvfSq) {
            let metric = vector_metric(source, &index.name).await?;
            ensure!(
                vector_metric(&target, &index.name).await? == metric,
                "distance metric changed for {name}.{}",
                index.name
            );
        }
    }
    // A legacy binary export has no indexes of its own. Still require all
    // applicable application indexes when independently verifying the result.
    if let Some(policy) = table_policy(name) {
        for &column in policy.scalar_indexes {
            if schema.field_with_name(column).is_ok() {
                ensure!(
                    has_scalar_index(&indexes, column),
                    "missing scalar index on {name}.{column}"
                );
            }
        }
        for &column in policy.fts_indexes {
            if schema.field_with_name(column).is_ok() {
                ensure!(
                    has_fts_index(&indexes, column),
                    "missing full-text index on {name}.{column}"
                );
            }
        }
        for &column in policy.vector_indexes {
            if schema.field_with_name(column).is_ok() && !has_vector_index(&indexes, column) {
                let present = target
                    .count_rows(Some(format!("{column} IS NOT NULL")))
                    .await?;
                ensure!(present == 0, "missing vector index on {name}.{column}");
            }
        }
    }
    for index in &indexes {
        let stats = target
            .index_stats(&index.name)
            .await?
            .context("missing index statistics")?;
        ensure!(stats.num_unindexed_rows == 0, "incomplete index {name}.{}", index.name);
    }
    tracing::info!(
        "Verified {name} source_version={} target_version={} rows={rows} columns={} \
         payload_bytes={payload_bytes} indexes={}",
        source.version().await?,
        target.version().await?,
        schema.fields().len(),
        indexes.len()
    );
    Ok(())
}

async fn vector_metric(table: &Table, name: &str) -> Result<lancedb::DistanceType> {
    table
        .index_stats(name)
        .await?
        .and_then(|s| s.distance_type)
        .with_context(|| format!("missing vector distance metric for {}.{name}", table.name()))
}

/// Rebuild existing indexes under their current names (including tables outside
/// the StaticFlow policy), then add any missing application indexes.
pub(super) async fn build_indexes(source: &Table, target: &Table) -> Result<()> {
    use static_flow_lance::lancedb::index::vector::{
        IvfFlatIndexBuilder, IvfPqIndexBuilder, IvfSqIndexBuilder,
    };
    let mut seen = BTreeSet::new();
    for old in source.list_indices().await? {
        if !seen.insert(old.name.clone()) {
            continue;
        }
        let index = match old.index_type {
            IndexType::BTree => Index::BTree(Default::default()),
            IndexType::Bitmap => Index::Bitmap(Default::default()),
            IndexType::LabelList => Index::LabelList(Default::default()),
            IndexType::FTS => Index::FTS(Default::default()),
            IndexType::NGram => Index::NGram(Default::default()),
            IndexType::ZoneMap => Index::ZoneMap(Default::default()),
            IndexType::IvfFlat | IndexType::IvfPq | IndexType::IvfSq => {
                let metric = vector_metric(source, &old.name).await?;
                match old.index_type {
                    IndexType::IvfFlat => {
                        Index::IvfFlat(IvfFlatIndexBuilder::default().distance_type(metric))
                    },
                    IndexType::IvfPq => {
                        Index::IvfPq(IvfPqIndexBuilder::default().distance_type(metric))
                    },
                    _ => Index::IvfSq(IvfSqIndexBuilder::default().distance_type(metric)),
                }
            },
            other => anyhow::bail!("unsupported index type {other} for {}", old.name),
        };
        target
            .create_index(&old.columns, index)
            .name(old.name.clone())
            .execute()
            .await
            .with_context(|| format!("failed to rebuild {}.{}", target.name(), old.name))?;
    }
    ensure_policy_indexes(target).await
}

pub(super) async fn check_version(db: &Connection, name: &str, version: u64) -> Result<()> {
    let live = open_table(db, name).await?;
    live.checkout_latest().await?;
    ensure!(
        live.version().await? == version,
        "{name} changed during rewrite, do not activate this copy"
    );
    Ok(())
}

pub(super) async fn require_untagged(table: &Table) -> Result<()> {
    ensure!(
        table.tags().await?.list().await?.is_empty() && table.list_branches().await?.is_empty(),
        "{} has tags or branches, preserve them explicitly before rewriting",
        table.name()
    );
    Ok(())
}

async fn inventory(db: &Connection, root: &Path) -> Result<BTreeSet<String>> {
    let catalog: BTreeSet<_> = db
        .table_names()
        .limit(10_000)
        .execute()
        .await?
        .into_iter()
        .collect();
    let mut disk = BTreeSet::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "lance") {
            ensure!(
                entry.file_type()?.is_dir(),
                "expected a local table directory at {}",
                path.display()
            );
            disk.insert(
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .context("invalid table name")?
                    .to_owned(),
            );
        }
    }
    ensure!(catalog == disk, "Lance catalog and table directories disagree at {}", root.display());
    Ok(catalog)
}

fn destination_path(source: &Path, destination: &Path, verify_only: bool) -> Result<PathBuf> {
    let path = if destination.try_exists()? {
        destination.canonicalize()?
    } else {
        ensure!(!verify_only, "verification requires an existing destination");
        let parent = destination.parent().context("missing destination parent")?;
        let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
        parent.canonicalize()?.join(
            destination
                .file_name()
                .context("missing destination name")?,
        )
    };
    ensure!(
        !path.starts_with(source) && !source.starts_with(&path),
        "source and destination must be disjoint"
    );
    if !path.try_exists()? {
        fs::create_dir(&path)?;
    }
    ensure!(path.is_dir(), "destination must be a directory");
    Ok(path)
}

/// Copy or verify a pinned generation in a separate directory, preserving IDs
/// and payloads.
pub async fn rewrite_storage(
    db_path: &Path,
    destination: &Path,
    table: Option<&str>,
    verify_only: bool,
    batch_size: usize,
) -> Result<()> {
    let root = db_path.canonicalize().context("missing source database")?;
    let source = connect_db(&root).await?;
    let all = inventory(&source, &root).await?;
    ensure!(!all.is_empty(), "no source tables found");
    let names = if let Some(name) = table {
        ensure!(all.contains(name), "source table {name} not found");
        BTreeSet::from([name.to_owned()])
    } else {
        all.clone()
    };
    let dest = destination_path(&root, destination, verify_only)?;
    let target = connect_db(&dest).await?;
    let existing = inventory(&target, &dest).await?;
    if verify_only {
        ensure!(
            names.is_subset(&existing) && (table.is_some() || names == existing),
            "destination inventory mismatch"
        );
    } else {
        ensure!(
            names.is_disjoint(&existing) && (table.is_some() || existing.is_empty()),
            "refusing to overwrite an existing destination"
        );
    }
    let mut versions = BTreeMap::new();
    for name in &names {
        let snapshot = open_table(&source, name).await?.checkout_current().await?;
        require_untagged(&snapshot).await?;
        let layout = target_schema(name, snapshot.schema().await?.as_ref())?;
        if !verify_only {
            rebuild_table_into_temp_db(&snapshot, &layout, &dest, name, batch_size).await?;
            let written = open_table(&target, name).await?;
            build_indexes(&snapshot, &written)
                .await
                .with_context(|| format!("indexing {name}"))?;
        }
        let written = open_table(&target, name).await?.checkout_current().await?;
        verify(&snapshot, &written, &layout, batch_size)
            .await
            .with_context(|| format!("verifying {name}"))?;
        versions.insert(name, (snapshot.version().await?, written.version().await?));
    }
    // An early table might have changed while a later table was being copied.
    // Recheck both ends only after the last byte has been verified.
    for (name, (before, after)) in versions {
        check_version(&source, name, before).await?;
        check_version(&target, name, after).await?;
    }
    if table.is_none() {
        ensure!(
            inventory(&source, &root).await? == all && inventory(&target, &dest).await? == all,
            "table inventory changed during rewrite"
        );
    }
    tracing::info!("Verified {} tables in {}", names.len(), dest.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use static_flow_lance::{
        arrow_array::{BinaryArray, Int32Array, StringArray},
        arrow_schema::Field,
    };
    use static_flow_store::{lancedb_api::StaticFlowDataStore, optimize::compact_table};
    use tempfile::tempdir;

    use super::*;
    use crate::{
        db::{ensure_scalar_index, ensure_table, upsert_images},
        schema::{image_schema, ImageRecord},
    };

    #[tokio::test]
    async fn rewrite_preserves_legacy_payloads_nulls_empty_tables_and_unknown_columns() -> Result<()>
    {
        let root = tempdir()?;
        let src = root.path().join("old");
        let dst = root.path().join("new");
        let db = connect_db(&src).await?;
        let schema = Arc::new(Schema::new_with_metadata(
            vec![
                Field::new("id", DataType::Utf8, false),
                Field::new("bytes", DataType::Binary, true),
                Field::new("extension", DataType::Int32, false),
            ],
            [("extension-version".into(), "v1".into())].into(),
        ));
        let payload = vec![67u8; 256 * 1024];
        let data = BinaryArray::from(vec![
            Some(&b"removed"[..]),
            Some(&b""[..]),
            None,
            Some(payload.as_slice()),
        ]);
        let rows = RecordBatch::try_new(schema.clone(), vec![
            Arc::new(StringArray::from(vec!["removed", "empty", "null", "file"])),
            Arc::new(data),
            Arc::new(Int32Array::from(vec![19, 20, 21, 22])),
        ])?;
        let original = db
            .create_table("interactive_assets", rows)
            .execute()
            .await?;
        original.delete("id = 'removed'").await?;
        let layout = target_schema("interactive_assets", &schema)?;
        let version = original.version().await?;
        assert!(storage::ensure_table(&db, "interactive_assets", layout)
            .await
            .is_err());
        assert_eq!(original.version().await?, version);
        db.create_empty_table("other", schema).execute().await?;
        rewrite_storage(&src, &dst, None, false, 2).await?;
        rewrite_storage(&src, &dst, None, true, 1).await?;
        let db = connect_db(&dst).await?;
        let table = open_table(&db, "interactive_assets").await?;
        storage::require_managed_blob(&table, "bytes").await?;
        assert!(storage::has_managed_blobs(table.schema().await?.as_ref()));
        assert_eq!(table.schema().await?.metadata()["extension-version"], "v1");
        assert!(lancedb::is_blob(table.schema().await?.field_with_name("bytes")?));
        assert_eq!(table.count_rows(None).await?, 3);
        let copy = root.path().join("next");
        rewrite_storage(&dst, &copy, None, false, 2).await?;
        rewrite_storage(&dst, &copy, None, true, 3).await?;
        assert_eq!(open_table(&db, "other").await?.count_rows(None).await?, 0);
        assert!(rewrite_storage(&src, &dst, None, false, 2).await.is_err());
        assert!(rewrite_storage(&src, &src, None, false, 1).await.is_err());
        assert!(rewrite_storage(&src, &src.join("nested"), None, false, 1)
            .await
            .is_err());
        assert!(!src.join("nested").exists());
        table
            .update()
            .column("extension", "99")
            .only_if("id = 'file'")
            .execute()
            .await?;
        let err = rewrite_storage(&src, &dst, None, true, 32)
            .await
            .expect_err("verify must reject changes in extension fields");
        assert!(format!("{err:#}").contains("extension differs"), "{err:#}");
        Ok(())
    }

    #[tokio::test]
    async fn rewrite_preserves_vector_index_name_and_distance_metric() -> Result<()> {
        use static_flow_lance::lancedb::{index::vector::IvfFlatIndexBuilder, DistanceType};
        let tmp = tempdir()?;
        let src = tmp.path().join("source");
        let dst = tmp.path().join("dest");
        let table = ensure_table(&connect_db(&src).await?, "images", image_schema()).await?;
        let mut records = vec![image("a", 1), image("b", 2), image("c", 3)];
        for (i, row) in records.iter_mut().enumerate() {
            let mut v = vec![0.0; static_flow_embedding::IMAGE_VECTOR_DIM];
            v[i] = 1.0;
            row.vector = Some(v);
        }
        upsert_images(&table, &records).await?;
        let flat = IvfFlatIndexBuilder::default().num_partitions(1);
        table
            .create_index(
                &["vector"],
                Index::IvfFlat(flat.clone().distance_type(DistanceType::Cosine)),
            )
            .name("custom_similarity".into())
            .execute()
            .await?;
        rewrite_storage(&src, &dst, None, false, 2).await?;
        let copy = open_table(&connect_db(&dst).await?, "images").await?;
        assert_eq!(vector_metric(&copy, "custom_similarity").await?, DistanceType::Cosine);
        copy.drop_index("custom_similarity").await?;
        copy.create_index(&["vector"], Index::IvfFlat(flat))
            .name("custom_similarity".into())
            .execute()
            .await?;
        let err = rewrite_storage(&src, &dst, None, true, 2)
            .await
            .expect_err("wrong metric");
        assert!(format!("{err:#}").contains("distance metric changed"), "{err:#}");
        Ok(())
    }

    #[tokio::test]
    async fn refuses_named_history_and_incomplete_index_copies() -> Result<()> {
        let tmp = tempdir()?;
        let source = tmp.path().join("source");
        let dest = tmp.path().join("dest");
        let db = connect_db(&source).await?;
        let table = ensure_table(&db, "images", image_schema()).await?;
        upsert_images(&table, &[image("asset", 1)]).await?;
        let version = table.version().await?;
        table.tags().await?.create("retained", version).await?;
        assert!(rewrite_storage(&source, &dest, None, false, 2)
            .await
            .is_err());
        assert!(!dest.join("images.lance").exists());
        table.tags().await?.delete("retained").await?;
        rewrite_storage(&source, &dest, None, false, 2).await?;
        let copy = open_table(&connect_db(&dest).await?, "images").await?;
        copy.drop_index("id_idx").await?;
        let err = rewrite_storage(&source, &dest, None, true, 2)
            .await
            .expect_err(
                "verification must include application indexes on a previously unindexed table",
            );
        assert!(format!("{err:#}").contains("missing scalar index"), "{err:#}");
        Ok(())
    }

    fn image(id: &str, byte: u8) -> ImageRecord {
        ImageRecord {
            id: id.into(),
            filename: format!("{id}.png"),
            data: vec![byte; 128 << 10],
            thumbnail: Some(vec![byte]),
            vector: None,
            metadata: "{}".into(),
            created_at: 123,
        }
    }

    async fn row_ids(table: &Table) -> Result<BTreeMap<String, u64>> {
        use static_flow_lance::lancedb::query::{ExecutableQuery, QueryBase, Select};
        let mut result = BTreeMap::new();
        let mut stream = table
            .query()
            .select(Select::columns(&["id"]))
            .with_row_id()
            .execute()
            .await?;
        while let Some(batch) = stream.try_next().await? {
            let ids = batch
                .column_by_name("id")
                .context("missing id")?
                .as_any()
                .downcast_ref::<StringArray>()
                .context("expected string id")?;
            let rows = batch
                .column_by_name("_rowid")
                .context("missing _rowid")?
                .as_any()
                .downcast_ref::<UInt64Array>()
                .context("expected u64 row id")?;
            for i in 0..batch.num_rows() {
                assert!(result
                    .insert(ids.value(i).to_owned(), rows.value(i))
                    .is_none());
            }
        }
        Ok(result)
    }

    #[tokio::test]
    async fn indexed_image_updates_compact_then_rewrite_without_row_address_aliasing() -> Result<()>
    {
        let root = tempdir()?;
        let src = root.path().join("old");
        let dst = root.path().join("new");
        let db = connect_db(&src).await?;
        let table = ensure_table(&db, "images", image_schema()).await?;
        upsert_images(&table, &[image("a", 1), image("b", 2), image("a", 3)]).await?;
        ensure_scalar_index(&table, "id").await?;
        upsert_images(&table, &[image("b", 4), image("c", 5)]).await?;
        upsert_images(&table, &[image("d", 6), image("e", 7)]).await?;
        table.delete("id = 'd'").await?;
        let before = row_ids(&table).await?;
        assert_eq!(before.len(), 4);
        compact_table(&table).await.map_err(anyhow::Error::msg)?;
        assert_eq!(before, row_ids(&table).await?);
        let blobs = table
            .fetch_blobs("data", &[before["c"], before["a"], before["c"], before["b"]])
            .await?;
        for (row, value) in [5, 1, 5, 4].into_iter().enumerate() {
            assert_eq!(blobs.value(row), vec![value; 128 << 10]);
        }
        rewrite_storage(&src, &dst, None, false, 2).await?;
        let target = connect_db(&dst).await?;
        let images = open_table(&target, "images").await?;
        let dataset = images.dataset().context("embedded dataset")?.get().await?;
        assert_eq!(dataset.get_fragments().len(), 1);
        let store =
            StaticFlowDataStore::connect(dst.to_str().context("UTF-8 temp directory")?).await?;
        for (id, byte) in [("a", 1), ("b", 4), ("c", 5), ("e", 7)] {
            assert_eq!(
                store
                    .get_image(id, false)
                    .await?
                    .context("missing payload")?
                    .bytes,
                vec![byte; 128 << 10]
            );
            assert_eq!(
                store
                    .get_image(&format!("{id}.png"), true)
                    .await?
                    .context("missing thumbnail")?
                    .bytes,
                vec![byte]
            );
        }
        assert!(store.get_image("d", false).await?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn thumbnail_uses_its_own_mime_type_and_null_thumbnails_serve_the_original() -> Result<()>
    {
        let root = tempdir()?;
        let db = connect_db(root.path()).await?;
        let table = ensure_table(&db, "images", image_schema()).await?;
        let mut svg = image("svg", 3);
        svg.filename = "diagram.svg".into();
        let mut jpg = image("jpg", 5);
        jpg.filename = "photo.jpg".into();
        jpg.thumbnail = None;
        upsert_images(&table, &[svg, jpg]).await?;
        let store = StaticFlowDataStore::connect(&root.path().to_string_lossy()).await?;
        let thumb = store.get_image("svg", true).await?.context("thumbnail")?;
        assert_eq!(thumb.mime_type, "image/png");
        assert_eq!(thumb.bytes.as_ref(), &[3]);
        let original = store.get_image("svg", false).await?.context("original")?;
        assert_eq!(original.mime_type, "image/svg+xml");
        let photo = store.get_image("jpg", true).await?.context("photo")?;
        assert_eq!(photo.mime_type, "image/jpeg");
        assert_eq!(photo.bytes.len(), 128 << 10);
        Ok(())
    }

    #[tokio::test]
    async fn interactive_assets_are_replaced_atomically_per_page() -> Result<()> {
        use static_flow_store::interactive_store::{InteractiveAssetRecord, InteractivePageStore};
        let dir = tempdir()?;
        let store =
            InteractivePageStore::connect(dir.path().to_str().context("UTF-8 temp directory")?)
                .await?;
        let asset = |page: &str, path: &str, byte: u8| InteractiveAssetRecord {
            id: format!("{page}/{path}"),
            page_id: page.into(),
            logical_path: path.into(),
            resolved_url: format!("https://example.org/{path}"),
            kind: "script".into(),
            mime_type: "application/javascript".into(),
            content_sha256: String::new(),
            size_bytes: 64 << 10,
            is_entry: false,
            http_status: 200,
            etag: None,
            last_modified: None,
            bytes: vec![byte; 64 << 10],
            created_at: 1,
            updated_at: 1,
        };
        store
            .replace_assets("page", &[asset("page", "a", 1), asset("page", "b", 2)])
            .await?;
        store
            .replace_assets("other", &[asset("other", "a", 3)])
            .await?;
        assert!(store
            .replace_assets("page", &[asset("other", "a", 4)])
            .await
            .is_err());
        assert_eq!(
            store
                .get_asset_blob("page", "a")
                .await?
                .context("missing payload")?
                .bytes,
            vec![1; 64 << 10]
        );
        store
            .replace_assets("page", &[asset("page", "b", 5), asset("page", "c", 6)])
            .await?;
        assert!(store.get_asset_blob("page", "a").await?.is_none());
        for (page, path, byte) in [("page", "b", 5), ("page", "c", 6), ("other", "a", 3)] {
            assert_eq!(
                store
                    .get_asset_blob(page, path)
                    .await?
                    .context("missing payload")?
                    .bytes,
                vec![byte; 64 << 10]
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn catch_up_is_idempotent_and_rejects_edits_to_copied_rows() -> Result<()> {
        let dir = tempdir()?;
        let src = dir.path().join("before");
        let dst = dir.path().join("after");
        let name = "api_behavior_events";
        let db = connect_db(&src).await?;
        let events = |ids: Vec<&str>| {
            RecordBatch::try_from_iter([(
                "event_id",
                Arc::new(StringArray::from(ids)) as arrow_array::ArrayRef,
            )])
        };
        let source = db
            .create_table(name, events(vec!["a", "b"])?)
            .execute()
            .await?;
        rewrite_storage(&src, &dst, None, false, 1).await?;
        source.add(events(vec!["c", "d"])?).execute().await?;
        catch_up_behavior_events(&src, &dst).await?;
        catch_up_behavior_events(&src, &dst).await?;
        source
            .update()
            .column("event_id", "'changed'")
            .only_if("event_id = 'b'")
            .execute()
            .await?;
        source.add(events(vec!["e"])?).execute().await?;
        assert!(catch_up_behavior_events(&src, &dst).await.is_err());
        let dest = connect_db(&dst).await?;
        assert_eq!(open_table(&dest, name).await?.count_rows(None).await?, 4);
        Ok(())
    }
}
