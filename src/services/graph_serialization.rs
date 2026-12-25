use crate::models::graph_export::*;
use crate::services::share_contents::{pages_of, pages_path};
use crate::time;
use anyhow::{anyhow, Result};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use visionclaw_domain::models::graph::GraphData;
use xml::writer::{EmitterConfig, XmlEvent};

/// How long an export can be downloaded before its file is removed.
const EXPORT_LIFETIME_HOURS: i64 = 24;

pub struct GraphSerializationService {
    pub storage_path: PathBuf,
    pub max_file_size: u64,
    pub compression_level: u32,
}

/// `text` as it stands between the quotes of a DOT string, on one line.
pub fn dot_quoted(text: &str) -> String {
    let text = text.replace('\\', r"\\").replace('"', r#"\""#);
    text.replace('\n', r"\n")
}

/// The text of a DOT string that [`dot_quoted`] wrote.
pub fn dot_unquoted(quoted: &str) -> String {
    let mut text = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => text.push('\n'),
                Some(other) => text.push(other),
                None => text.push('\\'),
            },
            c => text.push(c),
        }
    }
    text
}

impl GraphSerializationService {
    pub fn new(storage_path: PathBuf) -> Self {
        Self {
            storage_path,
            max_file_size: 100 * 1024 * 1024,
            compression_level: 6,
        }
    }

    /// Write one export file and return its response with the path it was written to.
    /// `create_shared_graph` moves that file, so it must not rebuild the name: it did, from
    /// `expires_at` instead of the write time, and every share failed with "not found".
    pub(crate) fn write_export(
        &self,
        graph: &GraphData,
        request: &ExportRequest,
    ) -> Result<(ExportResponse, PathBuf)> {
        let export_id = Uuid::new_v4().to_string();
        let filename = format!(
            "{}_{}.{}",
            export_id,
            time::timestamp_seconds(),
            request.format
        );
        let file_path = self.storage_path.join("exports").join(&filename);

        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let serialized_data = match request.format {
            ExportFormat::Json => self.serialize_to_json(graph, request)?,
            ExportFormat::Gexf => self.serialize_to_gexf(graph, request)?,
            ExportFormat::Graphml => self.serialize_to_graphml(graph, request)?,
            ExportFormat::Csv => self.serialize_to_csv(graph, request)?,
            ExportFormat::Dot => self.serialize_to_dot(graph, request)?,
        };

        let (final_data, compressed, file_size) = if request.compress {
            let compressed_data = self.compress_data(&serialized_data)?;
            let size = compressed_data.len() as u64;
            (compressed_data, true, size)
        } else {
            let size = serialized_data.len() as u64;
            (serialized_data.into_bytes(), false, size)
        };

        if file_size > self.max_file_size {
            return Err(anyhow!(
                "Export file size exceeds limit: {} bytes",
                file_size
            ));
        }

        // The record first: a file without one is taken for an old file.
        if let Some(pages) = pages_of(graph, &request.format) {
            fs::write(pages_path(&file_path), serde_json::to_vec(&pages)?)?;
        }
        fs::write(&file_path, &final_data)?;

        let download_url = format!("/api/graph/download/{}", export_id);
        let expires_at = time::now() + chrono::Duration::hours(EXPORT_LIFETIME_HOURS);

        Ok((
            ExportResponse {
                export_id,
                format: request.format.clone(),
                file_size,
                compressed,
                download_url,
                expires_at,
            },
            file_path,
        ))
    }

    pub async fn create_shared_graph(
        &self,
        graph: &GraphData,
        request: &ShareRequest,
        creator_id: Option<String>,
    ) -> Result<(SharedGraph, ShareResponse)> {
        let export_request = ExportRequest {
            format: request.export_format.clone(),
            graph_id: request.graph_id.clone(),
            include_metadata: request.include_metadata,
            compress: true,
            custom_attributes: None,
        };

        let (export_response, export_path) = self.write_export(graph, &export_request)?;

        let share_id = Uuid::new_v4();
        let shared_filename = format!("{}.{}", share_id, request.export_format);
        let shared_path = self.storage_path.join("shared").join(&shared_filename);

        if let Some(parent) = shared_path.parent() {
            fs::create_dir_all(parent)?;
        }

        if pages_path(&export_path).exists() {
            fs::rename(pages_path(&export_path), pages_path(&shared_path))?;
        }
        if let Err(e) = fs::rename(export_path, &shared_path) {
            // No share will ever point to its record.
            let _ = fs::remove_file(pages_path(&shared_path));
            return Err(e.into());
        }

        let mut shared_graph = SharedGraph::new(NewSharedGraph {
            title: request.title.clone(),
            description: request.description.clone(),
            creator_id,
            file_path: shared_path.to_string_lossy().to_string(),
            file_size: export_response.file_size,
            compressed: true,
            original_format: request.export_format.clone(),
            node_count: graph.nodes.len() as u32,
            edge_count: graph.edges.len() as u32,
        });

        shared_graph.id = share_id;
        shared_graph.is_public = request.is_public;

        if let Some(hours) = request.expires_in_hours {
            shared_graph.set_expiration(hours);
        }

        shared_graph.max_access_count = request.max_access_count;

        if let Some(password) = &request.password {
            shared_graph.password_hash = Some(bcrypt::hash(password, bcrypt::DEFAULT_COST)?);
        }

        let share_url = format!("/api/graph-export/shared/{}", share_id);
        let share_response = ShareResponse {
            share_id,
            share_url,
            qr_code_url: None,
            expires_at: shared_graph.expires_at,
            created_at: shared_graph.created_at,
        };

        Ok((shared_graph, share_response))
    }

    fn compress_data(&self, data: &str) -> Result<Vec<u8>> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::new(self.compression_level));
        encoder.write_all(data.as_bytes())?;
        Ok(encoder.finish()?)
    }

    fn serialize_to_json(&self, graph: &GraphData, request: &ExportRequest) -> Result<String> {
        let mut export_data = serde_json::Map::new();

        export_data.insert("nodes".to_string(), serde_json::to_value(&graph.nodes)?);
        export_data.insert("edges".to_string(), serde_json::to_value(&graph.edges)?);

        if request.include_metadata {
            let mut metadata = serde_json::Map::new();
            metadata.insert(
                "node_count".to_string(),
                serde_json::Value::Number(serde_json::Number::from(graph.nodes.len())),
            );
            metadata.insert(
                "edge_count".to_string(),
                serde_json::Value::Number(serde_json::Number::from(graph.edges.len())),
            );
            metadata.insert(
                "exported_at".to_string(),
                serde_json::Value::String(time::format_iso8601(&time::now())),
            );
            export_data.insert("metadata".to_string(), serde_json::Value::Object(metadata));
        }

        Ok(crate::utils::json::to_json_pretty(&export_data)?)
    }

    fn serialize_to_gexf(&self, graph: &GraphData, _request: &ExportRequest) -> Result<String> {
        let mut buffer = Vec::new();
        {
            let mut writer = EmitterConfig::new()
                .perform_indent(true)
                .create_writer(&mut buffer);

            writer.write(
                XmlEvent::start_element("gexf")
                    .attr("xmlns", "http://www.gexf.net/1.2draft")
                    .attr("version", "1.2"),
            )?;

            writer.write(
                XmlEvent::start_element("graph")
                    .attr("mode", "static")
                    .attr("defaultedgetype", "undirected"),
            )?;

            writer.write(XmlEvent::start_element("nodes"))?;
            for node in &graph.nodes {
                writer.write(
                    XmlEvent::start_element("node")
                        .attr("id", &node.id.to_string())
                        .attr("label", &node.label),
                )?;
                writer.write(XmlEvent::end_element())?;
            }
            writer.write(XmlEvent::end_element())?;

            writer.write(XmlEvent::start_element("edges"))?;
            for (idx, edge) in graph.edges.iter().enumerate() {
                writer.write(
                    XmlEvent::start_element("edge")
                        .attr("id", &idx.to_string())
                        .attr("source", &edge.source.to_string())
                        .attr("target", &edge.target.to_string())
                        .attr("weight", &edge.weight.to_string()),
                )?;
                writer.write(XmlEvent::end_element())?;
            }
            writer.write(XmlEvent::end_element())?;

            writer.write(XmlEvent::end_element())?;
            writer.write(XmlEvent::end_element())?;
        }

        Ok(String::from_utf8(buffer)?)
    }

    fn serialize_to_graphml(&self, graph: &GraphData, _request: &ExportRequest) -> Result<String> {
        let mut buffer = Vec::new();
        {
            let mut writer = EmitterConfig::new()
                .perform_indent(true)
                .create_writer(&mut buffer);

            writer.write(XmlEvent::start_element("graphml")
                .attr("xmlns", "http://graphml.graphdrawing.org/xmlns")
                .attr("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance")
                .attr("xsi:schemaLocation", "http://graphml.graphdrawing.org/xmlns http://graphml.graphdrawing.org/xmlns/1.0/graphml.xsd"))?;

            writer.write(
                XmlEvent::start_element("key")
                    .attr("id", "weight")
                    .attr("for", "edge")
                    .attr("attr.name", "weight")
                    .attr("attr.type", "double"),
            )?;
            writer.write(XmlEvent::end_element())?;

            writer.write(
                XmlEvent::start_element("graph")
                    .attr("id", "G")
                    .attr("edgedefault", "undirected"),
            )?;

            for node in &graph.nodes {
                writer.write(XmlEvent::start_element("node").attr("id", &node.id.to_string()))?;
                writer.write(XmlEvent::end_element())?;
            }

            for edge in &graph.edges {
                writer.write(
                    XmlEvent::start_element("edge")
                        .attr("source", &edge.source.to_string())
                        .attr("target", &edge.target.to_string()),
                )?;

                let weight = edge.weight;
                writer.write(XmlEvent::start_element("data").attr("key", "weight"))?;
                writer.write(XmlEvent::characters(&weight.to_string()))?;
                writer.write(XmlEvent::end_element())?;

                writer.write(XmlEvent::end_element())?;
            }

            writer.write(XmlEvent::end_element())?;
            writer.write(XmlEvent::end_element())?;
        }

        Ok(String::from_utf8(buffer)?)
    }

    fn serialize_to_csv(&self, graph: &GraphData, _request: &ExportRequest) -> Result<String> {
        let mut csv_data = String::from("source,target,weight\n");

        for edge in &graph.edges {
            csv_data.push_str(&format!(
                "{},{},{}\n",
                edge.source, edge.target, edge.weight
            ));
        }

        Ok(csv_data)
    }

    fn serialize_to_dot(&self, graph: &GraphData, _request: &ExportRequest) -> Result<String> {
        let mut dot_data = String::from("graph G {\n");

        for node in &graph.nodes {
            let label = dot_quoted(&node.label);
            dot_data.push_str(&format!("  {} [label=\"{}\"];\n", node.id, label));
        }

        for edge in &graph.edges {
            let weight = edge.weight;
            dot_data.push_str(&format!(
                "  {} -- {} [weight={}];\n",
                edge.source, edge.target, weight
            ));
        }

        dot_data.push_str("}\n");
        Ok(dot_data)
    }

    /// Remove export files past their lifetime, including those left by an
    /// earlier run of the server.
    pub async fn cleanup_expired_files(&self) -> Result<u64> {
        let mut cleaned_count = 0;

        let exports_dir = self.storage_path.join("exports");
        if exports_dir.exists() {
            cleaned_count += self
                .cleanup_directory(&exports_dir, EXPORT_LIFETIME_HOURS as u64 * 60 * 60)
                .await?;
        }

        Ok(cleaned_count)
    }

    async fn cleanup_directory(&self, dir: &Path, max_age_seconds: u64) -> Result<u64> {
        let mut count = 0;
        let cutoff_time =
            std::time::SystemTime::now() - std::time::Duration::from_secs(max_age_seconds);

        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if let Ok(metadata) = entry.metadata() {
                    if let Ok(created) = metadata.created() {
                        if created < cutoff_time && fs::remove_file(entry.path()).is_ok() {
                            count += 1;
                        }
                    }
                }
            }
        }

        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use tempfile::tempdir;

    #[tokio::test]
    async fn the_share_url_is_the_route_that_serves_it() {
        let dir = tempdir().unwrap();
        let service = GraphSerializationService::new(dir.path().to_path_buf());
        let (share, response) = service
            .create_shared_graph(&GraphData::new(), &ShareRequest::default(), None)
            .await
            .unwrap();
        // `graph_export_handler::configure_routes` mounts `/graph-export/shared/{id}` under `/api`.
        assert_eq!(
            response.share_url,
            format!("/api/graph-export/shared/{}", share.id)
        );
    }

    #[tokio::test]
    async fn test_json_serialization() {
        let temp_dir = tempdir().unwrap();
        let service = GraphSerializationService::new(temp_dir.path().to_path_buf());

        let mut graph = GraphData::new();
        let mut node = visionclaw_domain::models::node::Node::new("node_1".to_string())
            .with_label("Node 1".to_string())
            .with_position(0.0, 0.0, 0.0);
        node.id = 1;
        graph.nodes.push(node);

        let request = ExportRequest {
            format: ExportFormat::Json,
            ..Default::default()
        };

        let result = service.write_export(&graph, &request);
        assert!(result.is_ok());
    }
}
