//! lcp：ライブコーディング用エディタとエンジンの間のプロトコル（docs/protocol.md）のメッセージ型。
//!
//! 特定の言語に依存しない。位置は既定で UTF-8 のバイト単位（§4.1）。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const PROTOCOL: &str = "lcp/0.1";
/// 既定の待ち受けポート（§3.1）
pub const DEFAULT_PORT: u16 = 7770;

/// 半開区間 [from, to)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockKind {
    Player,
    Definition,
    Setup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockState {
    Idle,
    Live,
    Muted,
    Error,
    Pending,
}

/// §6.1
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub name: Option<String>,
    pub range: Range,
    pub kind: BlockKind,
    pub state: BlockState,
    /// 拡張：入れ子のブロック（ミュート・ソロの単位など）の親。トップレベルなら省略
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub parent: Option<String>,
    /// 拡張：ミキサーのトラック（ミュートでき、レベルメーターを持つ）。Stater ではレーンとバス
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub mixer: bool,
    /// 拡張：このブロックが使っている定義のブロック（Stater ではステートが使う `def lane`）。
    /// エディタは、ここに挙がったブロックが書き換えられたら、このブロックも「評価後に変更あり」にする
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub uses: Vec<String>,
}

/// §11.1
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub id: String,
    pub block_id: Option<String>,
    pub kind: String,
    pub range: Option<Range>,
    /// "replace" | "eol" | 拡張 "track"（ヘッダなどのトラック表示に付ける。本文には描かない）
    pub placement: String,
    pub channels: u32,
}

/// §11.3 のバイナリフレームを作る
pub fn stream_frame(stream_id: u16, engine_time: f64, data: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + data.len() * 4);
    out.push(1u8);
    out.push(0u8);
    out.extend_from_slice(&stream_id.to_le_bytes());
    out.extend_from_slice(&engine_time.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    for v in data {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControlKind {
    Knob,
    Slider,
    Toggle,
    Button,
    Xy,
    /// 拡張：オン／オフのボタンが並ぶステップ列（値は `x` `X` `.` の文字列）
    Beat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    Lin,
    Exp,
}

/// §8.1
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub id: String,
    pub block_id: String,
    pub kind: ControlKind,
    pub range: Range,
    pub value_range: Range,
    /// knob なら数値、beat なら文字列
    pub value: Value,
    pub min: f64,
    pub max: f64,
    pub curve: Curve,
    pub step: Option<f64>,
    pub precision: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// beat：区切りごとのステップ数（表示用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagSource {
    Parse,
    Eval,
    Runtime,
}

/// §9.1
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub severity: Severity,
    pub range: Range,
    pub doc_version: Option<u64>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub source: DiagSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_id: Option<String>,
}

/// §6.2 の target
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum EvalTarget {
    Blocks { blocks: Vec<String> },
    All { all: bool },
    Range { range: Range },
}

/// §6.2 の quantize
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Quantize {
    Named(String),
    Beats { beats: f64 },
}

/// エディタ → エンジン のメッセージ
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    #[serde(rename = "hello", rename_all = "camelCase")]
    Hello {
        id: u64,
        protocol: String,
        #[serde(default)]
        position_encodings: Vec<String>,
        #[serde(default)]
        token: Option<String>,
    },
    #[serde(rename = "doc/analyze", rename_all = "camelCase")]
    DocAnalyze {
        id: u64,
        doc_version: u64,
        text: String,
        /// 拡張：文書のファイルパス（相対パスの解決に使う）。未保存なら null
        #[serde(default)]
        path: Option<String>,
    },
    /// 別の文書に切り替えた（新規作成・別のファイルを開いた）。前の文書で評価した定義を忘れる
    #[serde(rename = "doc/open")]
    DocOpen { id: u64 },
    #[serde(rename = "eval", rename_all = "camelCase")]
    Eval {
        id: u64,
        doc_version: u64,
        text: String,
        target: EvalTarget,
        #[serde(default)]
        quantize: Option<Quantize>,
        #[serde(default)]
        atomic: Option<bool>,
        #[serde(default)]
        path: Option<String>,
    },
    #[serde(rename = "command/exec")]
    CommandExec { id: u64, text: String },
    #[serde(rename = "transport/hush")]
    TransportHush {
        id: u64,
        #[serde(default)]
        fade: Option<f64>,
    },
    #[serde(rename = "transport/panic")]
    TransportPanic { id: u64 },
    #[serde(rename = "block/mute", rename_all = "camelCase")]
    BlockMute {
        id: u64,
        block_id: String,
        muted: bool,
        #[serde(default)]
        quantize: Option<Quantize>,
    },
    #[serde(rename = "block/solo", rename_all = "camelCase")]
    BlockSolo {
        id: u64,
        /// null で解除
        block_id: Option<String>,
        #[serde(default)]
        quantize: Option<Quantize>,
    },
    #[serde(rename = "stream/subscribe", rename_all = "camelCase")]
    StreamSubscribe {
        id: u64,
        meter_ids: Vec<String>,
        #[serde(default)]
        rate: Option<f64>,
    },
    /// 通知（応答なし）
    #[serde(rename = "stream/unsubscribe", rename_all = "camelCase")]
    StreamUnsubscribe { stream_ids: Vec<u16> },
    /// 拡張：ブロックを鳴らす（どう切り替えるかは言語が決める）
    #[serde(rename = "block/play", rename_all = "camelCase")]
    BlockPlay {
        id: u64,
        block_id: String,
        #[serde(default)]
        quantize: Option<Quantize>,
    },
    #[serde(rename = "engine/state")]
    EngineState { id: u64 },
    #[serde(rename = "ping")]
    Ping {
        id: u64,
        #[serde(default)]
        t0: Option<f64>,
    },
    #[serde(rename = "control/set")]
    ControlSet {
        id: String,
        value: Value,
        #[serde(default)]
        gesture: Option<String>,
    },
}

/// 受信したテキストフレームの解釈結果
pub enum Incoming {
    Message(ClientMessage),
    /// 知らない type。要求（id が数値）なら unknown_type を返す
    Unknown { type_name: String, id: Option<u64> },
    /// 既知の type だがフィールドが不正
    Invalid { id: Option<u64>, message: String },
    /// JSON として読めない
    Malformed(String),
}

const KNOWN_TYPES: &[&str] = &[
    "hello",
    "doc/analyze",
    "doc/open",
    "eval",
    "command/exec",
    "transport/hush",
    "transport/panic",
    "block/mute",
    "block/solo",
    "block/play",
    "stream/subscribe",
    "stream/unsubscribe",
    "engine/state",
    "ping",
    "control/set",
];

pub fn parse_incoming(text: &str) -> Incoming {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return Incoming::Malformed(e.to_string()),
    };
    let type_name = v.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let id = v.get("id").and_then(|i| i.as_u64());
    if !KNOWN_TYPES.contains(&type_name.as_str()) {
        return Incoming::Unknown { type_name, id };
    }
    match serde_json::from_value::<ClientMessage>(v) {
        Ok(m) => Incoming::Message(m),
        Err(e) => Incoming::Invalid { id, message: e.to_string() },
    }
}

/// §14
pub mod code {
    pub const UNKNOWN_TYPE: &str = "unknown_type";
    pub const PROTOCOL_MISMATCH: &str = "protocol_mismatch";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const STALE_VERSION: &str = "stale_version";
    pub const COMMAND_FAILED: &str = "command_failed";
    pub const PARSE_ERROR: &str = "parse_error";
    pub const EVAL_FAILED: &str = "eval_failed";
    pub const UNKNOWN_BLOCK: &str = "unknown_block";
    pub const BAD_REQUEST: &str = "bad_request";
    pub const INTERNAL: &str = "internal";
}

/// 成功応答。`fields` はオブジェクトであること
pub fn ok(id: u64, fields: Value) -> Value {
    let mut v = json!({ "type": "result", "id": id, "ok": true });
    merge(&mut v, fields);
    v
}

/// 失敗応答
pub fn err(id: u64, code: &str, message: impl Into<String>, fields: Value) -> Value {
    let mut v = json!({ "type": "result", "id": id, "ok": false, "error": { "code": code, "message": message.into() } });
    merge(&mut v, fields);
    v
}

fn merge(v: &mut Value, fields: Value) {
    if let (Some(dst), Value::Object(src)) = (v.as_object_mut(), fields) {
        for (k, val) in src {
            dst.insert(k, val);
        }
    }
}

/// 上位番号が同じなら互換（`lcp/0.x` の x まで一致が必要。§13.1）
pub fn protocol_compatible(theirs: &str) -> bool {
    fn head(s: &str) -> Option<(&str, &str)> {
        let rest = s.strip_prefix("lcp/")?;
        let mut it = rest.split('.');
        Some((it.next()?, it.next().unwrap_or("0")))
    }
    match (head(theirs), head(PROTOCOL)) {
        (Some((a_major, a_minor)), Some((b_major, b_minor))) => {
            a_major == b_major && (a_major != "0" || a_minor == b_minor)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_eval_with_range_target() {
        let m = parse_incoming(r#"{"type":"eval","id":3,"docVersion":5,"text":"x","target":{"range":{"from":1,"to":1}}}"#);
        match m {
            Incoming::Message(ClientMessage::Eval { id: 3, doc_version: 5, target: EvalTarget::Range { range }, .. }) => {
                assert_eq!(range, Range { from: 1, to: 1 })
            }
            _ => panic!("unexpected"),
        }
    }

    #[test]
    fn parses_all_and_blocks_targets() {
        assert!(matches!(
            parse_incoming(r#"{"type":"eval","id":1,"docVersion":1,"text":"","target":{"all":true}}"#),
            Incoming::Message(ClientMessage::Eval { target: EvalTarget::All { all: true }, .. })
        ));
        assert!(matches!(
            parse_incoming(r#"{"type":"eval","id":1,"docVersion":1,"text":"","target":{"blocks":["a"]}}"#),
            Incoming::Message(ClientMessage::Eval { target: EvalTarget::Blocks { .. }, .. })
        ));
    }

    #[test]
    fn unknown_and_invalid() {
        assert!(matches!(parse_incoming(r#"{"type":"nope","id":9}"#), Incoming::Unknown { id: Some(9), .. }));
        assert!(matches!(parse_incoming(r#"{"type":"eval","id":2}"#), Incoming::Invalid { id: Some(2), .. }));
        assert!(matches!(parse_incoming("{"), Incoming::Malformed(_)));
    }

    #[test]
    fn parses_mute_solo_and_control_set() {
        assert!(matches!(
            parse_incoming(r#"{"type":"block/mute","id":4,"blockId":"a.b","muted":true}"#),
            Incoming::Message(ClientMessage::BlockMute { muted: true, .. })
        ));
        assert!(matches!(
            parse_incoming(r#"{"type":"block/solo","id":5,"blockId":null}"#),
            Incoming::Message(ClientMessage::BlockSolo { block_id: None, .. })
        ));
        assert!(matches!(
            parse_incoming(r#"{"type":"block/play","id":6,"blockId":"drop"}"#),
            Incoming::Message(ClientMessage::BlockPlay { .. })
        ));
        assert!(matches!(
            parse_incoming(r#"{"type":"control/set","id":"a.b.gain.0","value":0.5,"gesture":"change"}"#),
            Incoming::Message(ClientMessage::ControlSet { .. })
        ));
    }

    #[test]
    fn stream_frame_layout() {
        let f = stream_frame(3, 1.5, &[0.25, -1.0]);
        assert_eq!(f.len(), 24);
        assert_eq!(&f[0..4], &[1, 0, 3, 0]);
        assert_eq!(f64::from_le_bytes(f[4..12].try_into().unwrap()), 1.5);
        assert_eq!(u32::from_le_bytes(f[12..16].try_into().unwrap()), 2);
        assert_eq!(f32::from_le_bytes(f[20..24].try_into().unwrap()), -1.0);
    }

    #[test]
    fn protocol_versions() {
        assert!(protocol_compatible("lcp/0.1"));
        assert!(!protocol_compatible("lcp/0.2"));
        assert!(!protocol_compatible("xyz/0.1"));
    }
}
