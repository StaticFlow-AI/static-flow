use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use static_flow_embedding::{IMAGE_VECTOR_DIM, TEXT_VECTOR_DIM_EN, TEXT_VECTOR_DIM_ZH};
use static_flow_lance::{
    arrow_array::{
        builder::{
            BinaryBuilder, FixedSizeListBuilder, Float32Builder, Int32Builder, LargeBinaryBuilder,
            ListBuilder, StringBuilder, TimestampMillisecondBuilder,
        },
        ArrayRef, RecordBatch,
    },
    arrow_schema::{DataType, Field, Schema, TimeUnit},
    lancedb, storage,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Imported article before vector and timestamp columns are encoded.
pub struct ArticleRecord {
    /// Stable application identifier used for merges.
    pub id: String,
    /// Article heading.
    pub title: String,
    /// Primary Markdown body.
    pub content: String,
    /// English translation, when available.
    pub content_en: Option<String>,
    /// Short preview text.
    pub summary: String,
    /// Optional expanded summary.
    pub detailed_summary: Option<String>,
    /// Tags in display order.
    pub tags: Vec<String>,
    /// Primary category.
    pub category: String,
    /// Display name of the author.
    pub author: String,
    /// Publication date used by the site.
    pub date: String,
    /// Selected cover reference.
    pub featured_image: Option<String>,
    /// Estimated reading time in minutes.
    pub read_time: i32,
    /// Content type for selecting the renderer.
    pub article_kind: Option<String>,
    /// Original publication link for republished content.
    pub source_url: Option<String>,
    /// Linked interactive page, when present.
    pub interactive_page_id: Option<String>,
    /// English text embedding.
    pub vector_en: Option<Vec<f32>>,
    /// Chinese text embedding.
    pub vector_zh: Option<Vec<f32>>,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
    /// Last modification time in Unix milliseconds.
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// An original image and its optional thumbnail and embedding.
pub struct ImageRecord {
    /// Stable application identifier used for merges.
    pub id: String,
    /// Original file name.
    pub filename: String,
    /// Original encoded image bytes.
    pub data: Vec<u8>,
    /// Encoded thumbnail bytes stored inline.
    pub thumbnail: Option<Vec<u8>>,
    /// Image embedding, absent when the image has not been indexed.
    pub vector: Option<Vec<f32>>,
    /// Serialized source and image metadata.
    pub metadata: String,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Category or tag metadata for the public taxonomy.
pub struct TaxonomyRecord {
    /// Stable application identifier used for merges.
    pub id: String,
    /// Taxonomy namespace.
    pub kind: String,
    /// Lookup key within the namespace.
    pub key: String,
    /// Display label.
    pub name: String,
    /// Optional description displayed with the label.
    pub description: Option<String>,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
    /// Last modification time in Unix milliseconds.
    pub updated_at: i64,
}

/// Article columns and the fixed dimensions of both text embeddings.
pub fn article_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        storage::compressed_utf8_field("content", false),
        storage::compressed_utf8_field("content_en", true),
        Field::new("summary", DataType::Utf8, false),
        storage::compressed_utf8_field("detailed_summary", true),
        Field::new(
            "tags",
            DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
            false,
        ),
        storage::low_cardinality_utf8_field("category", false),
        storage::low_cardinality_utf8_field("author", false),
        Field::new("date", DataType::Utf8, false),
        Field::new("featured_image", DataType::Utf8, true),
        Field::new("read_time", DataType::Int32, false),
        storage::low_cardinality_utf8_field("article_kind", true),
        Field::new("source_url", DataType::Utf8, true),
        Field::new("interactive_page_id", DataType::Utf8, true),
        Field::new(
            "vector_en",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_EN as i32,
            ),
            true,
        ),
        Field::new(
            "vector_zh",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_ZH as i32,
            ),
            true,
        ),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("updated_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

/// Managed Blob v2 image payload and inline binary thumbnail columns.
pub fn image_schema() -> Arc<Schema> {
    storage::managed_schema(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("filename", DataType::Utf8, false),
        lancedb::blob("data", false),
        Field::new("thumbnail", DataType::Binary, true),
        Field::new(
            "vector",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                IMAGE_VECTOR_DIM as i32,
            ),
            true,
        ),
        Field::new("metadata", DataType::Utf8, false),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

/// The schema shared by tag and category rows.
pub fn taxonomy_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("kind", DataType::Utf8, false),
        Field::new("key", DataType::Utf8, false),
        Field::new("name", DataType::Utf8, false),
        Field::new("description", DataType::Utf8, true),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("updated_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

/// Encode a batch of articles and validate embedding dimensions.
pub fn build_article_batch(records: &[ArticleRecord]) -> Result<RecordBatch> {
    let mut id_builder = StringBuilder::new();
    let mut title_builder = StringBuilder::new();
    let mut content_builder = StringBuilder::new();
    let mut content_en_builder = StringBuilder::new();
    let mut summary_builder = StringBuilder::new();
    let mut detailed_summary_builder = StringBuilder::new();
    let mut tags_builder = ListBuilder::new(StringBuilder::new());
    let mut category_builder = StringBuilder::new();
    let mut author_builder = StringBuilder::new();
    let mut date_builder = StringBuilder::new();
    let mut featured_builder = StringBuilder::new();
    let mut read_time_builder = Int32Builder::new();
    let mut article_kind_builder = StringBuilder::new();
    let mut source_url_builder = StringBuilder::new();
    let mut interactive_page_id_builder = StringBuilder::new();
    let mut vector_en_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_EN as i32)
            .with_field(Field::new_list_field(DataType::Float32, false));
    let mut vector_zh_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_ZH as i32)
            .with_field(Field::new_list_field(DataType::Float32, false));
    let mut created_at_builder = TimestampMillisecondBuilder::new();
    let mut updated_at_builder = TimestampMillisecondBuilder::new();

    for record in records {
        id_builder.append_value(&record.id);
        title_builder.append_value(&record.title);
        content_builder.append_value(&record.content);
        if let Some(content_en) = &record.content_en {
            content_en_builder.append_value(content_en);
        } else {
            content_en_builder.append_null();
        }
        summary_builder.append_value(&record.summary);
        if let Some(detailed_summary) = &record.detailed_summary {
            detailed_summary_builder.append_value(detailed_summary);
        } else {
            detailed_summary_builder.append_null();
        }

        for tag in &record.tags {
            tags_builder.values().append_value(tag);
        }
        tags_builder.append(true);

        category_builder.append_value(&record.category);
        author_builder.append_value(&record.author);
        date_builder.append_value(&record.date);

        if let Some(featured) = &record.featured_image {
            featured_builder.append_value(featured);
        } else {
            featured_builder.append_null();
        }

        read_time_builder.append_value(record.read_time);
        if let Some(article_kind) = &record.article_kind {
            article_kind_builder.append_value(article_kind);
        } else {
            article_kind_builder.append_null();
        }
        if let Some(source_url) = &record.source_url {
            source_url_builder.append_value(source_url);
        } else {
            source_url_builder.append_null();
        }
        if let Some(interactive_page_id) = &record.interactive_page_id {
            interactive_page_id_builder.append_value(interactive_page_id);
        } else {
            interactive_page_id_builder.append_null();
        }

        match &record.vector_en {
            Some(vector) => {
                if vector.len() != TEXT_VECTOR_DIM_EN {
                    anyhow::bail!(
                        "article vector_en length {} does not match {}",
                        vector.len(),
                        TEXT_VECTOR_DIM_EN
                    );
                }
                for value in vector {
                    vector_en_builder.values().append_value(*value);
                }
                vector_en_builder.append(true);
            },
            None => {
                for _ in 0..TEXT_VECTOR_DIM_EN {
                    vector_en_builder.values().append_value(0.0);
                }
                vector_en_builder.append(false);
            },
        }

        match &record.vector_zh {
            Some(vector) => {
                if vector.len() != TEXT_VECTOR_DIM_ZH {
                    anyhow::bail!(
                        "article vector_zh length {} does not match {}",
                        vector.len(),
                        TEXT_VECTOR_DIM_ZH
                    );
                }
                for value in vector {
                    vector_zh_builder.values().append_value(*value);
                }
                vector_zh_builder.append(true);
            },
            None => {
                for _ in 0..TEXT_VECTOR_DIM_ZH {
                    vector_zh_builder.values().append_value(0.0);
                }
                vector_zh_builder.append(false);
            },
        }

        created_at_builder.append_value(record.created_at);
        updated_at_builder.append_value(record.updated_at);
    }

    let schema = article_schema();
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(id_builder.finish()),
        Arc::new(title_builder.finish()),
        Arc::new(content_builder.finish()),
        Arc::new(content_en_builder.finish()),
        Arc::new(summary_builder.finish()),
        Arc::new(detailed_summary_builder.finish()),
        Arc::new(tags_builder.finish()),
        Arc::new(category_builder.finish()),
        Arc::new(author_builder.finish()),
        Arc::new(date_builder.finish()),
        Arc::new(featured_builder.finish()),
        Arc::new(read_time_builder.finish()),
        Arc::new(article_kind_builder.finish()),
        Arc::new(source_url_builder.finish()),
        Arc::new(interactive_page_id_builder.finish()),
        Arc::new(vector_en_builder.finish()),
        Arc::new(vector_zh_builder.finish()),
        Arc::new(created_at_builder.finish()),
        Arc::new(updated_at_builder.finish()),
    ];

    Ok(RecordBatch::try_new(schema, arrays)?)
}

/// Encode borrowed image rows without copying the input record collection.
pub fn build_image_batch(records: &[&ImageRecord]) -> Result<RecordBatch> {
    let mut id_builder = StringBuilder::new();
    let mut filename_builder = StringBuilder::new();
    let mut data_builder = LargeBinaryBuilder::new();
    let mut thumb_builder = BinaryBuilder::new();
    let mut vector_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), IMAGE_VECTOR_DIM as i32)
            .with_field(Field::new_list_field(DataType::Float32, false));
    let mut metadata_builder = StringBuilder::new();
    let mut created_at_builder = TimestampMillisecondBuilder::new();

    for record in records {
        id_builder.append_value(&record.id);
        filename_builder.append_value(&record.filename);
        data_builder.append_value(&record.data);

        if let Some(thumb) = &record.thumbnail {
            thumb_builder.append_value(thumb);
        } else {
            thumb_builder.append_null();
        }

        match &record.vector {
            Some(vector) => {
                if vector.len() != IMAGE_VECTOR_DIM {
                    anyhow::bail!(
                        "image vector length {} does not match {}",
                        vector.len(),
                        IMAGE_VECTOR_DIM
                    );
                }
                for value in vector {
                    vector_builder.values().append_value(*value);
                }
                vector_builder.append(true);
            },
            None => {
                for _ in 0..IMAGE_VECTOR_DIM {
                    vector_builder.values().append_value(0.0);
                }
                vector_builder.append(false);
            },
        }

        metadata_builder.append_value(&record.metadata);
        created_at_builder.append_value(record.created_at);
    }

    let schema = image_schema();
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(id_builder.finish()),
        Arc::new(filename_builder.finish()),
        storage::blob_array(data_builder.finish())?,
        Arc::new(thumb_builder.finish()),
        Arc::new(vector_builder.finish()),
        Arc::new(metadata_builder.finish()),
        Arc::new(created_at_builder.finish()),
    ];

    Ok(RecordBatch::try_new(schema, arrays)?)
}

/// Encode taxonomy rows in storage column order.
pub fn build_taxonomy_batch(records: &[TaxonomyRecord]) -> Result<RecordBatch> {
    let mut id_builder = StringBuilder::new();
    let mut kind_builder = StringBuilder::new();
    let mut key_builder = StringBuilder::new();
    let mut name_builder = StringBuilder::new();
    let mut description_builder = StringBuilder::new();
    let mut created_at_builder = TimestampMillisecondBuilder::new();
    let mut updated_at_builder = TimestampMillisecondBuilder::new();

    for record in records {
        id_builder.append_value(&record.id);
        kind_builder.append_value(&record.kind);
        key_builder.append_value(&record.key);
        name_builder.append_value(&record.name);
        match &record.description {
            Some(description) => description_builder.append_value(description),
            None => description_builder.append_null(),
        }
        created_at_builder.append_value(record.created_at);
        updated_at_builder.append_value(record.updated_at);
    }

    let schema = taxonomy_schema();
    let arrays: Vec<ArrayRef> = vec![
        Arc::new(id_builder.finish()),
        Arc::new(kind_builder.finish()),
        Arc::new(key_builder.finish()),
        Arc::new(name_builder.finish()),
        Arc::new(description_builder.finish()),
        Arc::new(created_at_builder.finish()),
        Arc::new(updated_at_builder.finish()),
    ];

    Ok(RecordBatch::try_new(schema, arrays)?)
}
