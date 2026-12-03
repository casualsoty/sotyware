//! Sync items (ADR-056): what the vault holds by reference because it can
//! be large, the gaming notes overlay's notes (`note:<id>`) and the
//! autoclicker's macros (`macro:<id>`).
//!
//! A record of an item kind carries small metadata (a note's title and
//! place, a macro's name) and a [`Blob`]: the content encrypted under its
//! own random key, in chunks of at most [`CHUNK`] bytes, each stored at the
//! account service as an immutable item (`/v1/items/<chunk id>`). The vault
//! holds the blob's key, its SHA-256 and its chunk ids, so:
//!
//! - the vault stays small (a reference, not a 50,000-character note);
//! - a key rotation re-encrypts only the vault, which holds the item keys;
//! - the service sees opaque chunks of random ids and their sizes only.
//!
//! A chunk is never changed: a changed content is a new blob, and chunks
//! no record refers to any more are deleted by the next sync once they are
//! an hour old by the service's clock (so a blob another computer uploaded
//! a moment ago, for a vault it has not written yet, survives). Every
//! record kind that refers to items, now or in a later version, does it in
//! `data.blob.chunks`; that is how a sync knows which chunks are in use.
//!
//! Pure here: formats, hashes, the sources. The requests are in `mod.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::crypto::sha256_hex;
use super::vault::Record;

/// The most plaintext one chunk holds: encrypted and base64-encoded it
/// stays under the service's `MAX_ITEM` (1,500,000 bytes).
pub const CHUNK: usize = 1024 * 1024;

/// How old (by the service's clock) a chunk no record refers to must be
/// before a sync deletes it.
pub const ORPHAN_AGE_MS: i64 = 3_600_000;

/// An item's encrypted content, as the vault refers to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blob {
    /// The content's own key (base64), only ever inside the vault.
    pub key: String,
    /// SHA-256 of the plaintext, hex: checked after decrypting.
    pub sha256: String,
    pub size: u64,
    /// The chunk ids in order.
    pub chunks: Vec<String>,
}

impl Blob {
    /// The blob a record's data refers to.
    pub fn of(data: &Value) -> Option<Self> {
        serde_json::from_value(data.get("blob")?.clone()).ok()
    }
}

/// Every chunk id the records refer to, whatever their kind.
pub fn referenced_chunks<'a>(
    records: impl IntoIterator<Item = &'a Record>,
) -> std::collections::BTreeSet<String> {
    records
        .into_iter()
        .filter_map(|r| r.data.get("blob")?.get("chunks")?.as_array())
        .flatten()
        .filter_map(|c| c.as_str().map(str::to_owned))
        .collect()
}

/// The blobs the records refer to, by their content's SHA-256: content
/// this device has can reuse one instead of uploading it again.
pub fn blobs_by_content<'a>(
    records: impl IntoIterator<Item = &'a Record>,
) -> BTreeMap<String, Blob> {
    records
        .into_iter()
        .filter(|r| !r.deleted)
        .filter_map(|r| Blob::of(&r.data))
        .map(|b| (b.sha256.clone(), b))
        .collect()
}

/// `content` cut into chunks of at most [`CHUNK`] bytes (one empty chunk
/// for empty content).
pub fn chunks(content: &[u8]) -> Vec<&[u8]> {
    if content.is_empty() {
        vec![content]
    } else {
        content.chunks(CHUNK).collect()
    }
}

/// A record's data without its blob: what the item says besides its
/// content.
pub fn meta_of(data: &Value) -> Value {
    let mut meta = data.clone();
    if let Some(m) = meta.as_object_mut() {
        m.remove("blob");
    }
    meta
}

/// `v` with every object's keys sorted, so equal values hash equally.
fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                out.insert(k.clone(), canonical(&m[k]));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// What an item is, in one hash: its metadata and its content's hash.
pub fn state_hash(meta: &Value, content_sha: &str) -> String {
    sha256_hex(format!("{}\n{content_sha}", canonical(meta)).as_bytes())
}

/// One thing this device has, as a source exports it.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalItem {
    /// A JSON object without a `blob` field.
    pub meta: Value,
    pub content: Vec<u8>,
}

impl LocalItem {
    pub fn content_hash(&self) -> String {
        sha256_hex(&self.content)
    }

    /// The record data for this item stored as `blob`.
    pub fn data(&self, blob: &Blob) -> Value {
        let mut data = self.meta.clone();
        if let Some(m) = data.as_object_mut() {
            m.insert(
                "blob".into(),
                serde_json::to_value(blob).expect("serializes"),
            );
        }
        data
    }
}

/// What this device last agreed with the vault on, for one item: the
/// item's [`state_hash`] then and the record data. It is the item's merge
/// base, so an upload or download that failed is tried again later
/// instead of being taken for a change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedItem {
    pub state: String,
    pub data: Value,
}

/// A kind of item and where its things live on this computer.
pub trait ItemSource: Send + Sync {
    /// The record key prefix, one of `vault::ITEM_KINDS`.
    fn kind(&self) -> &'static str;
    /// Everything of this kind on this computer, by id.
    fn export(&self) -> Result<BTreeMap<String, LocalItem>, String>;
    /// Writes a synced item; returns its content as stored (which may be
    /// normalised).
    fn apply(&self, id: &str, meta: &Value, content: &[u8]) -> Result<Vec<u8>, String>;
    /// Removes a synced deletion (nothing if it is gone).
    fn remove(&self, id: &str) -> Result<(), String>;
}

/// The notes of the gaming notes overlay (ADR-052): title and place in
/// the vault, the text as the blob.
pub struct NoteItems(pub Arc<crate::overlay::NotesOverlay>);

impl ItemSource for NoteItems {
    fn kind(&self) -> &'static str {
        "note:"
    }

    fn export(&self) -> Result<BTreeMap<String, LocalItem>, String> {
        Ok(self
            .0
            .synced_notes()
            .map_err(|e| e.message)?
            .into_iter()
            .map(|n| {
                (
                    n.id,
                    LocalItem {
                        meta: json!({ "title": n.title, "pinned": n.pinned, "position": n.position }),
                        content: n.body.into_bytes(),
                    },
                )
            })
            .collect())
    }

    fn apply(&self, id: &str, meta: &Value, content: &[u8]) -> Result<Vec<u8>, String> {
        let body = std::str::from_utf8(content).map_err(|_| "a synced note is not text")?;
        let title = meta["title"].as_str().ok_or("a synced note has no title")?;
        self.0
            .apply_synced_note(
                id,
                title,
                body,
                meta["pinned"].as_bool().unwrap_or(false),
                meta["position"].as_i64().unwrap_or(0),
            )
            .map_err(|e| e.message)?;
        Ok(content.to_vec())
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        self.0.remove_synced_note(id).map_err(|e| e.message)
    }
}

/// The autoclicker's macros (ADR-050): the name in the vault, the whole
/// macro document as the blob.
pub struct MacroItems(pub Arc<crate::automation::Automation>);

impl ItemSource for MacroItems {
    fn kind(&self) -> &'static str {
        "macro:"
    }

    fn export(&self) -> Result<BTreeMap<String, LocalItem>, String> {
        Ok(self
            .0
            .synced_macros()
            .map_err(|e| e.message)?
            .into_iter()
            .map(|(id, text)| {
                let name = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["name"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                (
                    id,
                    LocalItem {
                        meta: json!({ "name": name }),
                        content: text.into_bytes(),
                    },
                )
            })
            .collect())
    }

    fn apply(&self, id: &str, _meta: &Value, content: &[u8]) -> Result<Vec<u8>, String> {
        let text = std::str::from_utf8(content).map_err(|_| "a synced macro is not text")?;
        self.0
            .apply_synced_macro(id, text)
            .map(String::into_bytes)
            .map_err(|e| e.message)
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        self.0.remove_synced_macro(id).map_err(|e| e.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(data: Value) -> Record {
        Record {
            rev: 1,
            updated_at: 1,
            device: "d".into(),
            deleted: false,
            data,
        }
    }

    #[test]
    fn content_is_cut_into_chunks_the_service_accepts() {
        assert_eq!(chunks(b"").len(), 1);
        assert_eq!(chunks(&vec![7; CHUNK]).len(), 1);
        let big = vec![7; 2 * CHUNK + 1];
        let parts = chunks(&big);
        assert_eq!(
            parts.iter().map(|c| c.len()).collect::<Vec<_>>(),
            [CHUNK, CHUNK, 1]
        );
        // A full chunk, encrypted and base64-encoded, fits the service.
        let key = super::super::crypto::SecretKey::generate();
        let env = super::super::crypto::encrypt_item(&key, "a", "c", 0, 1, &vec![0; CHUNK]);
        assert!(env.len() < 1_500_000, "{}", env.len());
    }

    #[test]
    fn hashes_ignore_key_order_but_not_content() {
        let a = json!({ "title": "T", "pinned": false, "position": 3 });
        let b: Value =
            serde_json::from_str(r#"{"position":3,"title":"T","pinned":false}"#).unwrap();
        assert_eq!(state_hash(&a, "x"), state_hash(&b, "x"));
        assert_ne!(state_hash(&a, "x"), state_hash(&a, "y"));
        let c = json!({ "title": "T", "pinned": true, "position": 3 });
        assert_ne!(state_hash(&a, "x"), state_hash(&c, "x"));
    }

    #[test]
    fn records_name_their_blobs_and_metadata() {
        let item = LocalItem {
            meta: json!({ "name": "Farm" }),
            content: b"{}".to_vec(),
        };
        let blob = Blob {
            key: "k".into(),
            sha256: item.content_hash(),
            size: 2,
            chunks: vec!["c1".into(), "c2".into()],
        };
        let data = item.data(&blob);
        assert_eq!(Blob::of(&data), Some(blob.clone()));
        assert_eq!(meta_of(&data), item.meta);
        let mut tomb = rec(Value::Null);
        tomb.deleted = true;
        let records = [rec(data), rec(json!({ "config": {} })), tomb];
        assert_eq!(
            referenced_chunks(&records).into_iter().collect::<Vec<_>>(),
            ["c1", "c2"]
        );
        assert_eq!(blobs_by_content(&records)[&item.content_hash()], blob);
    }
}
