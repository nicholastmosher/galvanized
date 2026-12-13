//! The block editor over the document's `block_editor: [...]` automerge
//! field, edited through an app-owned RichEditor session (ticket 011): the
//! blocks serialize to a ProseMirror document, the RichEditor edits it
//! natively (no keystroke reaches the automerge doc), and every
//! revision-stamped change serializes back.

use crate::{Block, DocData};
use nsh_base::rich_editor::{
    extensions::{ExtensionManager, starter},
    model::{Node, Schema, SchemaError},
    state::{EditorState, EditorStateConfig},
    view::{EditorSession, NodeViews},
};
use nsh_core::prelude::*;
use serde_json::{Value, json};

/// The editor's starter schema + tables, built once and shared.
fn block_schema() -> Schema {
    static SCHEMA: std::sync::OnceLock<Schema> = std::sync::OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            ExtensionManager::with_core(vec![
                nsh_base::rich_editor::extensions::kit::starter_kit(),
                nsh_base::rich_editor::extensions::kit::table_kit(),
            ])
            .expect("the block editor's schema builds")
            .schema()
            .clone()
        })
        .clone()
}

/// The blocks as a ProseMirror JSON document (the RichEditor's content).
pub(crate) fn blocks_to_doc(blocks: &[Block]) -> Value {
    let mut content: Vec<Value> = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        let block = &blocks[i];
        match block.kind.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = block.kind[1..].parse().unwrap_or(1);
                content.push(json!({"type": "heading", "attrs": {"level": level},
                                    "content": [text_node(&block.text)]}));
            }
            "bullet" | "ordered" => {
                // One list node per run of consecutive same-kind blocks.
                let list_type = if block.kind == "bullet" {
                    "bulletList"
                } else {
                    "orderedList"
                };
                let mut items: Vec<Value> = Vec::new();
                let mut j = i;
                while j < blocks.len() && blocks[j].kind == block.kind {
                    items.push(json!({"type": "listItem",
                                      "content": [p(&blocks[j].text)]}));
                    j += 1;
                }
                content.push(json!({"type": list_type, "content": items}));
                i = j;
                continue;
            }
            "todo" => {
                let mut items: Vec<Value> = Vec::new();
                let mut j = i;
                while j < blocks.len() && blocks[j].kind == "todo" {
                    items.push(json!({"type": "taskItem",
                                      "attrs": {"checked": blocks[j].checked},
                                      "content": [p(&blocks[j].text)]}));
                    j += 1;
                }
                content.push(json!({"type": "taskList", "content": items}));
                i = j;
                continue;
            }
            "quote" | "blockquote" => {
                content.push(json!({"type": "blockquote",
                                    "content": [p(&block.text)]}));
            }
            "code" | "codeBlock" => {
                content.push(json!({"type": "codeBlock",
                                    "content": [text_node(&block.text)]}));
            }
            "table" | "tableBlock" => {
                let rows = block.rows.clone().unwrap_or_default();
                let mut trs: Vec<Value> = Vec::new();
                for (ri, row) in rows.iter().enumerate() {
                    let cell = |text: &str| {
                        json!({
                            "type": if ri == 0 { "tableHeader" } else { "tableCell" },
                            "content": [p(text)]
                        })
                    };
                    let cells: Vec<Value> = row.iter().map(|t| cell(t)).collect();
                    trs.push(json!({"type": "tableRow", "content": cells}));
                }
                if !trs.is_empty() {
                    content.push(json!({"type": "table", "content": trs}));
                }
            }
            _ => content.push(json!({"type": "paragraph",
                                     "content": [p(&block.text)]})),
        }
        i += 1;
    }
    json!({"type": "doc", "content": content})
}

fn p(text: &str) -> Value {
    json!({"type": "paragraph", "content": [text_node(text)]})
}

fn text_node(text: &str) -> Value {
    if text.is_empty() {
        json!({"type": "text"})
    } else {
        json!({"type": "text", "text": text})
    }
}

pub(crate) fn doc_to_blocks(doc: &Value) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let empty: Vec<Value> = Vec::new();
    let top = doc
        .get("content")
        .and_then(|c| c.as_array())
        .unwrap_or(&empty);
    for node in top {
        let kind = node.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let inline_text = |node: &Value| -> String {
            node.get("content")
                .and_then(|c| c.as_array())
                .map(|kids| {
                    kids.iter()
                        .filter_map(|child| {
                            child.get("type").and_then(|t| t.as_str()).map(|t| {
                                if t == "text" {
                                    child.get("text").and_then(|x| x.as_str()).unwrap_or("")
                                } else {
                                    ""
                                }
                            })
                        })
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default()
        };
        match kind {
            "heading" => {
                let level = node
                    .get("attrs")
                    .and_then(|a| a.get("level"))
                    .and_then(|l| l.as_u64())
                    .unwrap_or(1);
                blocks.push(Block::new(&format!("h{level}"), &inline_text(node)));
            }
            "blockquote" => {
                let text = node
                    .get("content")
                    .and_then(|c| c.as_array())
                    .map(|kids| kids.iter().map(&inline_text).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                blocks.push(Block::new("quote", &text));
            }
            "codeBlock" => {
                blocks.push(Block::new("code", &inline_text(node)));
            }
            "bulletList" | "orderedList" => {
                let items = node
                    .get("content")
                    .and_then(|c| c.as_array())
                    .map(|kids| {
                        kids.iter()
                            .map(|item| {
                                item.get("content")
                                    .and_then(|c| c.as_array())
                                    .map(|ps| {
                                        ps.iter().map(&inline_text).collect::<Vec<_>>().join("\n")
                                    })
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let k = if kind == "bulletList" {
                    "bullet"
                } else {
                    "ordered"
                };
                for line in items.lines() {
                    blocks.push(Block::new(k, line));
                }
                if items.is_empty() {
                    blocks.push(Block::new(k, ""));
                }
            }
            "taskList" => {
                let items = node
                    .get("content")
                    .and_then(|c| c.as_array())
                    .cloned()
                    .unwrap_or_default();
                for item in items {
                    let checked = item
                        .get("attrs")
                        .and_then(|a| a.get("checked"))
                        .and_then(|c| c.as_bool())
                        .unwrap_or(false);
                    let text = item
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|ps| ps.iter().map(&inline_text).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default();
                    let mut b = Block::new("todo", &text);
                    b.checked = checked;
                    blocks.push(b);
                }
            }
            "table" => {
                let rows = node
                    .get("content")
                    .and_then(|c| c.as_array())
                    .map(|trs| {
                        trs.iter()
                            .map(|tr| {
                                tr.get("content")
                                    .and_then(|c| c.as_array())
                                    .map(|tds| {
                                        tds.iter()
                                            .map(|td| {
                                                td.get("content")
                                                    .and_then(|c| c.as_array())
                                                    .map(|ps| {
                                                        ps.iter()
                                                            .map(&inline_text)
                                                            .collect::<Vec<_>>()
                                                            .join("\n")
                                                    })
                                                    .unwrap_or_default()
                                            })
                                            .collect::<Vec<_>>()
                                    })
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let mut b = Block::new("table", "");
                b.rows = Some(rows);
                blocks.push(b);
            }
            "paragraph" => blocks.push(Block::new("text", &inline_text(node))),
            _ => {}
        }
    }
    blocks
}

/// The session for `blocks`: starter + tables, markdown + starter plugins.
pub(crate) fn build_session(blocks: &[Block]) -> Result<EditorSession, Box<dyn std::error::Error>> {
    let schema = block_schema();
    let mut config = EditorStateConfig::new(schema.clone()).plugins(starter::plugins(&schema));
    let doc = schema.node_from_json(&blocks_to_doc(blocks))?;
    config = config.doc(doc);
    let state = EditorState::create(config)?;
    Ok(EditorSession::new(state, NodeViews::new()))
}

/// A node built by the schema (kept for the codec's tests).
#[allow(dead_code)]
fn schema_node(schema: &Schema, name: &str, content: Vec<Node>) -> Node {
    schema
        .node(
            name,
            None,
            nsh_base::rich_editor::model::Fragment::from(content),
            vec![],
        )
        .expect("a known schema node")
}
