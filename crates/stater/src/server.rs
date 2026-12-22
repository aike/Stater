//! lcp（docs/protocol.md）の WebSocket サーバー。L1 ＋ ライブコマンド。
//!
//! 1 度に 1 つのエディタだけを受け付ける（新しい接続が来たら古い接続を閉じる）。
//! エンジン本体はオーディオスレッドにあるので、`AudioCmd` で操作し、
//! `EngineEvent` を受け取って `eval/applied` と `block/state` を通知する。

use stater_core::dsp::util_nodes::ControlValue;
use stater_core::lang::ast::{parse_beat_steps, Timing, TransitionCall};
use std::collections::{HashMap, HashSet};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use serde_json::{json, Value};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, WebSocket};

use lcp::{code, BlockKind, BlockState, ClientMessage, DiagSource, Diagnostic, EvalTarget, Incoming, Range, Severity};
use stater_core::lang::outline::ItemKind;
use stater_core::lang::parser::parse_command;
use stater_core::runtime::{EngineEvent, EvalOutcome};
use stater_core::session::{self, Analysis, Session};

/// オーディオスレッドへの指示
pub enum AudioCmd {
    /// CLI のファイル監視によるリロード
    Reload(stater_core::lang::ast::Program),
    Eval {
        program: stater_core::lang::ast::Program,
        ticket: u64,
        start_candidates: Vec<String>,
        control_values: Vec<(String, ControlValue)>,
        base_dir: Option<PathBuf>,
        reply: Sender<Result<EvalOutcome, String>>,
    },
    Exec { call: TransitionCall, reply: Sender<Result<String, String>> },
    Hush(f64),
    Panic,
    SetControl { id: String, value: ControlValue },
    Mute { lane: String, muted: bool },
    Solo(Option<String>),
    Query { reply: Sender<Snapshot> },
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub active: Option<String>,
    pub beat: f64,
}

const REPLY_TIMEOUT: Duration = Duration::from_secs(3);

/// エディタ（Tauri の WebView、または開発時の Vite）以外のブラウザページからの接続を拒否する
fn origin_allowed(origin: Option<&str>) -> bool {
    match origin {
        None => true,
        Some(o) => {
            o == "tauri://localhost"
                || o == "http://tauri.localhost"
                || o == "https://tauri.localhost"
                || o.starts_with("http://localhost:")
                || o.starts_with("http://127.0.0.1:")
        }
    }
}

pub fn spawn(port: u16, cmd_tx: Sender<AudioCmd>, ev_rx: Receiver<EngineEvent>, log: impl Fn(&str) + Send + 'static) -> anyhow::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("cannot listen on 127.0.0.1:{}: {}", port, e))?;
    listener.set_nonblocking(true)?;
    log(&format!("stater: lcp server listening on ws://127.0.0.1:{}/lcp", port));
    std::thread::spawn(move || {
        let mut server = Server::new(cmd_tx);
        let mut client: Option<WebSocket<TcpStream>> = None;
        loop {
            let mut busy = false;

            match listener.accept() {
                Ok((stream, addr)) => {
                    busy = true;
                    match accept(stream) {
                        Ok(ws) => {
                            if let Some(mut old) = client.take() {
                                let _ = old.close(None);
                                let _ = old.flush();
                            }
                            log(&format!("stater: editor connected ({})", addr));
                            client = Some(ws);
                        }
                        Err(e) => log(&format!("stater: rejected connection from {}: {}", addr, e)),
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => log(&format!("stater: accept error: {}", e)),
            }

            // エンジンからの通知
            let mut out: Vec<Value> = Vec::new();
            while let Ok(ev) = ev_rx.try_recv() {
                busy = true;
                out.extend(server.on_engine_event(ev));
            }

            if let Some(ws) = client.as_mut() {
                let mut drop_client = false;
                match ws.read() {
                    Ok(Message::Text(t)) => {
                        busy = true;
                        out.extend(server.handle(t.as_str()));
                    }
                    Ok(Message::Close(_)) => drop_client = true,
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(tungstenite::Error::ConnectionClosed) | Err(tungstenite::Error::AlreadyClosed) => drop_client = true,
                    Err(e) => {
                        log(&format!("stater: connection error: {}", e));
                        drop_client = true;
                    }
                }
                for msg in out.drain(..) {
                    if ws.send(Message::text(msg.to_string())).is_err() {
                        drop_client = true;
                        break;
                    }
                }
                for frame in server.take_frames() {
                    if drop_client || ws.send(Message::binary(frame)).is_err() {
                        drop_client = true;
                        break;
                    }
                }
                if drop_client {
                    log("stater: editor disconnected");
                    client = None;
                    server.streams.clear();
                }
            } else {
                server.take_frames();
            }

            if !busy {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    });
    Ok(())
}

fn accept(stream: TcpStream) -> anyhow::Result<WebSocket<TcpStream>> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    // ハンドシェイクを送ってこない接続で、サーバー全体が止まらないようにする
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let origin = req.headers().get("origin").and_then(|o| o.to_str().ok());
        if origin_allowed(origin) {
            Ok(resp)
        } else {
            let mut r = ErrorResponse::new(Some("origin not allowed".into()));
            *r.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
            Err(r)
        }
    };
    let ws = tungstenite::accept_hdr(stream, check).map_err(|e| anyhow::anyhow!("{}", e))?;
    // 以後の読み取りは短いタイムアウトでポーリングする
    ws.get_ref().set_read_timeout(Some(Duration::from_millis(5)))?;
    Ok(ws)
}

struct PendingEval {
    eval_id: String,
    block_ids: Vec<String>,
}

struct Server {
    cmd_tx: Sender<AudioCmd>,
    session: Session,
    session_id: String,
    started: Instant,
    /// 最後に受け取った文書の解析結果
    analysis: Analysis,
    doc_version: u64,
    next_ticket: u64,
    pending: HashMap<u64, PendingEval>,
    /// 最後の評価が失敗したブロック
    failed: HashSet<String>,
    active: Option<String>,
    /// ミュート中のレーンとソロ中のレーン（エンジンと同じ内容。状態の表示用）
    muted: HashSet<String>,
    solo: Option<String>,
    /// 予約中の遷移（ステート名と、切り替わる見込みの通算拍）
    /// 予約中の遷移（行き先が None なら無名のステート＝無音）
    next: Option<(Option<String>, f64)>,
    /// エンジン時刻の基準（最後に届いたイベントのエンジン時刻と、受け取った時刻）。ping の応答に使う
    clock_ref: Option<(f64, Instant)>,
    /// 最後の再生位置（接続したエディタに最初に送る）
    position: Option<stater_core::runtime::Position>,
    /// メーターの購読：streamId → メーター ID（= トラックのブロック ID か `master`）
    streams: HashMap<u16, String>,
    next_stream: u16,
    /// 送信待ちのバイナリフレーム（§11.3）
    frames: Vec<Vec<u8>>,
}

impl Server {
    fn new(cmd_tx: Sender<AudioCmd>) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        Server {
            cmd_tx,
            session: Session::new(),
            session_id: format!("s-{:x}", (nanos as u64) ^ std::process::id() as u64),
            started: Instant::now(),
            analysis: Analysis::default(),
            doc_version: 0,
            next_ticket: 1,
            pending: HashMap::new(),
            failed: HashSet::new(),
            active: None,
            muted: HashSet::new(),
            solo: None,
            next: None,
            clock_ref: None,
            position: None,
            streams: HashMap::new(),
            next_stream: 1,
            frames: Vec::new(),
        }
    }

    fn handle(&mut self, text: &str) -> Vec<Value> {
        match lcp::parse_incoming(text) {
            Incoming::Message(m) => self.handle_message(m),
            Incoming::Unknown { type_name, id: Some(id) } => {
                vec![lcp::err(id, code::UNKNOWN_TYPE, format!("unknown message type '{}'", type_name), json!({}))]
            }
            Incoming::Unknown { .. } => vec![],
            Incoming::Invalid { id: Some(id), message } => vec![lcp::err(id, code::BAD_REQUEST, message, json!({}))],
            Incoming::Invalid { id: None, .. } | Incoming::Malformed(_) => vec![],
        }
    }

    fn handle_message(&mut self, m: ClientMessage) -> Vec<Value> {
        match m {
            ClientMessage::Hello { id, protocol, position_encodings, .. } => {
                if !lcp::protocol_compatible(&protocol) {
                    return vec![lcp::err(id, code::PROTOCOL_MISMATCH, format!("engine speaks {}, editor speaks {}", lcp::PROTOCOL, protocol), json!({}))];
                }
                if !position_encodings.is_empty() && !position_encodings.iter().any(|e| e == "utf-8") {
                    return vec![lcp::err(id, code::PROTOCOL_MISMATCH, "this engine only supports the utf-8 position encoding", json!({}))];
                }
                let mut out = vec![lcp::ok(
                    id,
                    json!({
                        "protocol": lcp::PROTOCOL,
                        "engine": { "name": "stater", "version": env!("CARGO_PKG_VERSION"), "language": "stater", "fileExtensions": [".stater"] },
                        "positionEncoding": "utf-8",
                        "capabilities": {
                            "analyze": true, "blocks": true, "controls": true, "controlFeedback": false,
                            "meters": ["level", "scope", "spectrum", "keys"], "highlights": false, "completion": false, "hover": false, "inlineValues": false,
                            // 反映のタイミングは言語の規則で決まる（再生中のステートの構造変更はループの終わり、on 節は小節頭）
                            "quantize": [],
                            "commands": true, "mute": true,
                            // 拡張：レーンとバスのレベルメーター（placement "track"）と、loop_count などの位置（transport）
                            "transport": true,
                            // 拡張：block/play と、ヘッダに出す見出し（Stater の用語）
                            "play": true,
                            "blockLabels": { "player": "state", "child": "lane" }
                        },
                        "session": { "id": self.session_id }
                    }),
                )];
                out.push(self.block_state_notification());
                out.push(self.transport_json(self.position.as_ref()));
                out
            }
            ClientMessage::DocAnalyze { id, doc_version, text, path } => {
                self.set_doc(doc_version, &text);
                let mut diagnostics = self.parse_diagnostics(doc_version);
                diagnostics.extend(self.sample_diagnostics(doc_version, path.as_deref(), None));
                vec![lcp::ok(
                    id,
                    json!({
                        "docVersion": doc_version,
                        "blocks": self.blocks_json(),
                        "controls": self.controls_json(None),
                        "meters": self.meters_json(),
                        "diagnostics": diagnostics,
                    }),
                )]
            }
            // 前の文書で評価した定義（entry やステート）を忘れる。鳴っている音はそのまま
            ClientMessage::DocOpen { id } => {
                self.session = Session::new();
                vec![lcp::ok(id, json!({})), self.block_state_notification()]
            }
            ClientMessage::Eval { id, doc_version, text, target, path, .. } => self.eval(id, doc_version, &text, target, path),
            ClientMessage::CommandExec { id, text } => {
                let call = match parse_command(text.trim()) {
                    Ok(c) => c,
                    Err(e) => return vec![lcp::err(id, code::COMMAND_FAILED, e.message, json!({}))],
                };
                let (tx, rx) = crossbeam_channel::bounded(1);
                let _ = self.cmd_tx.send(AudioCmd::Exec { call, reply: tx });
                match rx.recv_timeout(REPLY_TIMEOUT) {
                    Ok(Ok(msg)) => vec![lcp::ok(id, json!({ "message": msg }))],
                    Ok(Err(msg)) => vec![lcp::err(id, code::COMMAND_FAILED, msg, json!({}))],
                    Err(_) => vec![lcp::err(id, code::INTERNAL, "audio thread did not respond", json!({}))],
                }
            }
            ClientMessage::StreamSubscribe { id, meter_ids, .. } => {
                let streams: Vec<Value> = meter_ids
                    .into_iter()
                    .map(|m| {
                        let sid = self.next_stream;
                        self.next_stream = self.next_stream.wrapping_add(1).max(1);
                        self.streams.insert(sid, m.clone());
                        json!({ "meterId": m, "streamId": sid })
                    })
                    .collect();
                vec![lcp::ok(id, json!({ "streams": streams }))]
            }
            ClientMessage::StreamUnsubscribe { stream_ids } => {
                for s in stream_ids {
                    self.streams.remove(&s);
                }
                vec![]
            }
            // Stater では、ステートへ次の小節で切り替える（goto(x, bar)）
            ClientMessage::BlockPlay { id, block_id, .. } => {
                let Some(b) = self.analysis.block(&block_id) else {
                    return vec![lcp::err(id, code::UNKNOWN_BLOCK, format!("unknown block '{}'", block_id), json!({}))];
                };
                let (ItemKind::State, Some(name)) = (b.kind, b.name.clone()) else {
                    return vec![lcp::err(id, code::COMMAND_FAILED, format!("'{}' is not a state", block_id), json!({}))];
                };
                let call = TransitionCall::Goto { state: Some(name), timing: Timing::Bar };
                let (tx, rx) = crossbeam_channel::bounded(1);
                let _ = self.cmd_tx.send(AudioCmd::Exec { call, reply: tx });
                match rx.recv_timeout(REPLY_TIMEOUT) {
                    Ok(Ok(msg)) => vec![lcp::ok(id, json!({ "message": msg })), self.block_state_notification()],
                    Ok(Err(msg)) => {
                        let hint = if msg.starts_with("unknown state") { " (evaluate it first)" } else { "" };
                        vec![lcp::err(id, code::COMMAND_FAILED, format!("{}{}", msg, hint), json!({}))]
                    }
                    Err(_) => vec![lcp::err(id, code::INTERNAL, "audio thread did not respond", json!({}))],
                }
            }
            ClientMessage::TransportHush { id, fade } => {
                let _ = self.cmd_tx.send(AudioCmd::Hush(fade.unwrap_or(0.05)));
                vec![lcp::ok(id, json!({}))]
            }
            ClientMessage::TransportPanic { id } => {
                let _ = self.cmd_tx.send(AudioCmd::Panic);
                vec![lcp::ok(id, json!({}))]
            }
            ClientMessage::EngineState { id } => {
                let (tx, rx) = crossbeam_channel::bounded(1);
                let _ = self.cmd_tx.send(AudioCmd::Query { reply: tx });
                let snap = rx.recv_timeout(REPLY_TIMEOUT).ok();
                let blocks: Vec<Value> = self.blocks_json().into_iter().map(|b| json!({ "id": b.id, "state": b.state })).collect();
                vec![lcp::ok(
                    id,
                    json!({
                        "blocks": blocks,
                        "transport": {
                            "playing": snap.as_ref().map(|s| s.active.is_some()).unwrap_or(false),
                            "beat": snap.as_ref().map(|s| s.beat).unwrap_or(0.0),
                            "state": snap.and_then(|s| s.active),
                        }
                    }),
                )]
            }
            ClientMessage::Ping { id, .. } => vec![lcp::ok(id, json!({ "engineTime": self.engine_time_now() }))],
            // 通知なので応答しない
            ClientMessage::ControlSet { id, value, .. } => {
                let value = match &value {
                    Value::Number(n) => n.as_f64().map(ControlValue::Num),
                    Value::String(s) => parse_beat_steps(s).ok().map(|(steps, _)| ControlValue::Steps(steps)),
                    _ => None,
                };
                if let Some(value) = value {
                    let _ = self.cmd_tx.send(AudioCmd::SetControl { id, value });
                }
                vec![]
            }
            ClientMessage::BlockMute { id, block_id, muted, .. } => {
                let Some(engine_id) = self.track_engine_id(&block_id) else {
                    return vec![lcp::err(id, code::UNKNOWN_BLOCK, format!("'{}' is not a lane or bus (mute works per track)", block_id), json!({}))];
                };
                if muted {
                    self.muted.insert(block_id.clone());
                } else {
                    self.muted.remove(&block_id);
                }
                let _ = self.cmd_tx.send(AudioCmd::Mute { lane: engine_id, muted });
                vec![lcp::ok(id, json!({})), self.block_state_notification()]
            }
            ClientMessage::BlockSolo { id, block_id, .. } => {
                if let Some(b) = &block_id {
                    if !self.is_lane(b) {
                        return vec![lcp::err(id, code::UNKNOWN_BLOCK, format!("'{}' is not a lane (solo works per lane)", b), json!({}))];
                    }
                }
                self.solo = block_id.clone();
                let _ = self.cmd_tx.send(AudioCmd::Solo(block_id));
                vec![lcp::ok(id, json!({})), self.block_state_notification()]
            }
        }
    }

    fn set_doc(&mut self, doc_version: u64, text: &str) {
        self.analysis = session::analyze(text);
        self.doc_version = doc_version;
    }

    fn eval(&mut self, id: u64, doc_version: u64, text: &str, target: EvalTarget, path: Option<String>) -> Vec<Value> {
        self.set_doc(doc_version, text);

        let targets: Vec<String> = match target {
            EvalTarget::All { .. } => self.analysis.blocks.iter().map(|b| b.id.clone()).collect(),
            EvalTarget::Blocks { blocks } => {
                if let Some(missing) = blocks.iter().find(|b| self.analysis.block(b).is_none()) {
                    return vec![lcp::err(id, code::UNKNOWN_BLOCK, format!("unknown block '{}'", missing), json!({ "docVersion": doc_version }))];
                }
                blocks
            }
            EvalTarget::Range { range } => self.analysis.blocks_in_range(range.from, range.to),
        };
        if targets.is_empty() {
            return vec![lcp::err(id, code::EVAL_FAILED, "no block to evaluate here", json!({ "docVersion": doc_version, "diagnostics": [] }))];
        }
        let only_defs = targets.iter().all(|t| self.analysis.block(t).is_some_and(|b| b.kind == ItemKind::Def));
        // ステートが使っている def lane も、その時点の内容で評価したことにする（def の中のノブも評価済みになる）
        let mut targets = targets;
        let used: Vec<String> = targets.iter().filter_map(|t| self.analysis.block(t)).flat_map(|b| b.uses.clone()).collect();
        for u in used {
            if !targets.contains(&u) {
                targets.push(u);
            }
        }

        let prepared = match self.session.prepare(&self.analysis, &targets) {
            Ok(p) => p,
            Err(diags) => {
                for d in &diags {
                    if let Some(b) = &d.block_id {
                        self.failed.insert(b.clone());
                    }
                }
                let diagnostics: Vec<Diagnostic> = diags.iter().map(|d| to_lcp_diag(d, doc_version, DiagSource::Parse)).collect();
                let n = targets.iter().filter(|t| self.failed.contains(*t)).count();
                return vec![
                    lcp::err(id, code::PARSE_ERROR, format!("{} block(s) have syntax errors; nothing was applied", n), json!({ "docVersion": doc_version, "diagnostics": diagnostics })),
                    self.block_state_notification(),
                ];
            }
        };

        let ticket = self.next_ticket;
        self.next_ticket += 1;

        // def lane だけの評価は、構文を確かめるだけで音には何もしない（使っているステートを評価したときに反映される）
        if only_defs {
            self.session.commit(prepared.commits);
            for t in &targets {
                self.failed.remove(t);
            }
            let eval_id = format!("e-{:04}", ticket);
            let at = self.position.as_ref().map(|p| p.beat).unwrap_or(0.0);
            let users: Vec<String> = self
                .analysis
                .blocks
                .iter()
                .filter(|b| b.uses.iter().any(|u| targets.contains(u)))
                .filter_map(|b| b.name.clone())
                .collect();
            let note = if users.is_empty() {
                "def lane: no state uses it yet".to_string()
            } else {
                format!("def lane: applied when you evaluate the state that uses it ({})", users.join(", "))
            };
            let scheduled: Vec<Value> = targets.iter().map(|b| json!({ "blockId": b, "atBeat": at })).collect();
            return vec![
                lcp::ok(id, json!({ "docVersion": doc_version, "evalId": eval_id, "scheduled": scheduled, "diagnostics": [], "controls": self.controls_json(Some(&targets)) })),
                log_msg("info", note),
                json!({ "type": "eval/applied", "evalId": eval_id, "blockIds": targets, "atBeat": at }),
                self.block_state_notification(),
            ];
        }

        let base_dir = path.as_deref().and_then(|p| std::path::Path::new(p).parent()).map(|p| p.to_path_buf());
        let (tx, rx) = crossbeam_channel::bounded(1);
        let _ = self.cmd_tx.send(AudioCmd::Eval {
            program: prepared.program,
            ticket,
            start_candidates: prepared.start_candidates,
            control_values: prepared.control_values,
            base_dir,
            reply: tx,
        });
        let outcome = match rx.recv_timeout(REPLY_TIMEOUT) {
            Ok(r) => r,
            Err(_) => return vec![lcp::err(id, code::INTERNAL, "audio thread did not respond", json!({ "docVersion": doc_version }))],
        };

        match outcome {
            Err(message) => {
                let block = Session::attribute_error(&self.analysis, &message, &targets);
                let range = block
                    .and_then(|b| self.analysis.header_range(text, &b.id))
                    .map(|(from, to)| Range { from, to })
                    .unwrap_or(Range { from: 0, to: 0 });
                let block_id = block.map(|b| b.id.clone());
                for t in &targets {
                    self.failed.insert(t.clone());
                }
                let diag = Diagnostic {
                    severity: Severity::Error,
                    range,
                    doc_version: Some(doc_version),
                    message: message.clone(),
                    code: None,
                    source: DiagSource::Eval,
                    block_id,
                };
                vec![
                    lcp::err(id, code::EVAL_FAILED, message, json!({ "docVersion": doc_version, "diagnostics": [diag] })),
                    self.block_state_notification(),
                ]
            }
            Ok(outcome) => {
                self.session.commit(prepared.commits);
                for t in &targets {
                    self.failed.remove(t);
                }
                let eval_id = format!("e-{:04}", ticket);
                let scheduled: Vec<Value> = targets.iter().map(|b| json!({ "blockId": b, "atBeat": outcome.at_beat })).collect();
                let mut out = vec![lcp::ok(
                    id,
                    json!({
                        "docVersion": doc_version,
                        "evalId": eval_id,
                        "scheduled": scheduled,
                        "diagnostics": [],
                        "controls": self.controls_json(Some(&targets)),
                    }),
                )];
                if let Some(s) = &outcome.started {
                    self.active = Some(s.clone());
                    out.push(log_msg("info", format!("started state '{}'", s)));
                }
                // 見つからないサンプルは無音になる（演奏は止めない）。評価したときにエラーとして知らせる
                for d in self.sample_diagnostics(doc_version, path.as_deref(), Some(&targets)) {
                    out.push(log_msg("error", d.message));
                }
                if outcome.applied_now {
                    out.push(json!({ "type": "eval/applied", "evalId": eval_id, "blockIds": targets, "atBeat": outcome.at_beat }));
                } else {
                    self.pending.insert(ticket, PendingEval { eval_id, block_ids: targets });
                }
                out.push(self.block_state_notification());
                out
            }
        }
    }

    fn on_engine_event(&mut self, ev: EngineEvent) -> Vec<Value> {
        match ev {
            EngineEvent::Applied { ticket, at_beat } => {
                let Some(p) = self.pending.remove(&ticket) else { return vec![] };
                vec![
                    json!({ "type": "eval/applied", "evalId": p.eval_id, "blockIds": p.block_ids, "atBeat": at_beat }),
                    self.block_state_notification(),
                ]
            }
            EngineEvent::ActiveChanged { state, .. } => {
                if self.active == state {
                    return vec![];
                }
                self.active = state.clone();
                if state.is_none() {
                    // 停止したので、ループ境界を待っていた変更は反映されない（定義としては確定済み）
                    self.pending.clear();
                }
                let msg = match &state {
                    Some(s) => format!("state → '{}'", s),
                    None => "stopped".to_string(),
                };
                vec![log_msg("info", msg), self.block_state_notification()]
            }
            EngineEvent::LaneMixCleared => {
                // エンジンと同じく、バス以外（レーン）のミュートとソロを外す
                let lanes: Vec<String> = self.muted.iter().filter(|id| self.is_lane(id)).cloned().collect();
                for id in lanes {
                    self.muted.remove(&id);
                }
                self.solo = None;
                vec![self.block_state_notification()]
            }
            EngineEvent::NextChanged { next } => {
                self.next = next;
                vec![self.block_state_notification()]
            }
            EngineEvent::Position(pos) => {
                if let Some(p) = &pos {
                    self.clock_ref = Some((p.engine_time, Instant::now()));
                }
                self.position = pos;
                vec![self.transport_json(self.position.as_ref())]
            }
            EngineEvent::Meters { time, levels } => {
                self.clock_ref = Some((time, Instant::now()));
                if self.streams.is_empty() {
                    return vec![];
                }
                let levels: HashMap<String, Vec<f32>> = levels.into_iter().collect();
                let mut frames = Vec::new();
                for (sid, meter) in &self.streams {
                    let key = match meter.as_str() {
                        "master" => Some("master".to_string()),
                        m => self.track_engine_id(m).or_else(|| Some(m.to_string())),
                    };
                    // 鳴っていないトラック（再生中でないステートのレーンなど）は 0 を送る
                    let v = key.and_then(|k| levels.get(&k).cloned()).unwrap_or_else(|| vec![0.0; 4]);
                    frames.push(lcp::stream_frame(*sid, time, &v));
                }
                self.frames.extend(frames);
                vec![]
            }
        }
    }

    fn block_state(&self, b: &session::Block) -> BlockState {
        if self.failed.contains(&b.id) {
            return BlockState::Error;
        }
        if b.kind == ItemKind::Bus && self.muted.contains(&b.id) && self.session.is_committed(&b.id) {
            return BlockState::Muted;
        }
        if self.pending.values().any(|p| p.block_ids.contains(&b.id)) {
            return BlockState::Pending;
        }
        match b.kind {
            ItemKind::State => {
                if b.name.is_some() && b.name == self.active {
                    BlockState::Live
                } else {
                    BlockState::Idle
                }
            }
            _ => {
                if self.session.is_committed(&b.id) {
                    BlockState::Live
                } else {
                    BlockState::Idle
                }
            }
        }
    }

    /// 今のエンジン時刻の見積もり（オーディオスレッドから届いた最後の時刻 + そこからの経過）
    fn engine_time_now(&self) -> f64 {
        match self.clock_ref {
            Some((t, at)) => t + at.elapsed().as_secs_f64(),
            None => self.started.elapsed().as_secs_f64(),
        }
    }

    pub fn take_frames(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.frames)
    }

    /// ミキサーのトラック（レーンかバス）のブロック ID を、エンジンの ID に直す
    fn track_engine_id(&self, block_id: &str) -> Option<String> {
        if self.is_lane(block_id) {
            return Some(block_id.to_string());
        }
        let b = self.analysis.block(block_id)?;
        match (b.kind, &b.name) {
            (ItemKind::Bus, Some(name)) => Some(stater_core::runtime::bus_mute_id(name)),
            _ => None,
        }
    }

    /// §10.1 の transport。拡張として、再生中のステートのブロック ID、`loopCount`、ループ内の小節を付ける
    fn transport_json(&self, pos: Option<&stater_core::runtime::Position>) -> Value {
        match pos {
            Some(p) => {
                let state = self
                    .analysis
                    .blocks
                    .iter()
                    .find(|b| b.kind == ItemKind::State && b.name.as_deref() == Some(p.state.as_str()))
                    .map(|b| b.id.clone())
                    .unwrap_or_else(|| p.state.clone());
                let steps: Vec<Value> = p
                    .steps
                    .iter()
                    .map(|s| json!({ "id": s.id, "originBeat": s.origin_beat, "stepBeats": s.step_beats, "length": s.len }))
                    .collect();
                json!({
                    "type": "transport", "playing": true, "tempo": p.tempo, "beat": p.beat, "beatsPerBar": 4,
                    "engineTime": p.engine_time,
                    "state": state, "loopCount": p.loop_count, "bar": p.bar, "loopBars": p.loop_bars,
                    "barStartBeat": p.bar_start_beat, "steps": steps,
                })
            }
            None => json!({ "type": "transport", "playing": false }),
        }
    }

    /// §11.1：トラック（レーンとバス）ごとのレベルメーターと、全体の `master`
    fn meters_json(&self) -> Vec<lcp::Meter> {
        let mut out = vec![lcp::Meter { id: "master".into(), block_id: None, kind: "level".into(), range: None, placement: "track".into(), channels: 2 }];
        for b in self.blocks_json().into_iter().filter(|b| b.mixer) {
            out.push(lcp::Meter {
                id: b.id.clone(),
                block_id: Some(b.id),
                kind: "level".into(),
                range: Some(b.range),
                placement: "track".into(),
                channels: 2,
            });
        }
        // 本文中のメーター：エディタが `meter.level()` などの範囲を置き換えて描く
        for b in &self.analysis.blocks {
            for m in &b.meters {
                out.push(lcp::Meter {
                    id: m.id.clone(),
                    block_id: Some(m.block_id.clone()),
                    kind: m.kind.clone(),
                    range: Some(Range { from: m.start, to: m.end }),
                    placement: "replace".into(),
                    channels: 2,
                });
            }
        }
        out
    }

    fn is_lane(&self, id: &str) -> bool {
        self.analysis.blocks.iter().any(|b| b.lanes.iter().any(|l| l.id == id))
    }

    fn lane_state(&self, parent: &session::Block, lane: &session::LaneInfo) -> BlockState {
        let audible = match &self.solo {
            Some(s) => s == &lane.id,
            None => !self.muted.contains(&lane.id),
        };
        if !audible {
            BlockState::Muted
        } else {
            match self.block_state(parent) {
                BlockState::Live => BlockState::Live,
                BlockState::Pending => BlockState::Pending,
                _ => BlockState::Idle,
            }
        }
    }

    /// トップレベルのブロックと、その子（レーン）。子は `parent` を持つ
    fn blocks_json(&self) -> Vec<lcp::Block> {
        let mut out = Vec::new();
        for b in &self.analysis.blocks {
            out.push(lcp::Block {
                id: b.id.clone(),
                name: b.name.clone(),
                range: Range { from: b.start, to: b.end },
                kind: match b.role() {
                    session::BlockRole::Player => BlockKind::Player,
                    session::BlockRole::Definition => BlockKind::Definition,
                    session::BlockRole::Setup => BlockKind::Setup,
                },
                state: self.block_state(b),
                parent: None,
                mixer: b.kind == ItemKind::Bus,
                uses: b.uses.clone(),
            });
            for l in &b.lanes {
                out.push(lcp::Block {
                    id: l.id.clone(),
                    name: Some(l.name.clone()),
                    range: Range { from: l.start, to: l.end },
                    kind: BlockKind::Player,
                    state: self.lane_state(b, l),
                    parent: Some(b.id.clone()),
                    mixer: true,
                    uses: vec![],
                });
            }
        }
        out
    }

    /// 文書のコントロール（`only` を指定したら、そのブロックのものだけ）
    fn controls_json(&self, only: Option<&[String]>) -> Vec<lcp::Control> {
        self.analysis
            .blocks
            .iter()
            .filter(|b| only.is_none_or(|ids| ids.contains(&b.id)))
            .flat_map(|b| b.controls.iter())
            .map(|c| lcp::Control {
                id: c.id.clone(),
                block_id: c.block_id.clone(),
                kind: if c.beat.is_some() { lcp::ControlKind::Beat } else { lcp::ControlKind::Knob },
                range: Range { from: c.start, to: c.end },
                value_range: Range { from: c.value_start, to: c.value_end },
                value: match &c.beat {
                    Some(b) => json!(b.steps),
                    None => json!(c.value),
                },
                groups: c.beat.as_ref().map(|b| b.groups.clone()),
                min: c.min,
                max: c.max,
                curve: match c.curve {
                    stater_core::lang::ast::KnobCurve::Lin => lcp::Curve::Lin,
                    stater_core::lang::ast::KnobCurve::Exp => lcp::Curve::Exp,
                },
                step: c.step,
                precision: c.precision,
                unit: None,
                label: Some(c.label.clone()),
            })
            .collect()
    }

    /// 拡張（protocol.md §6.4）：ブロックの状態が変わったときの通知
    fn block_state_notification(&self) -> Value {
        let blocks: Vec<Value> = self.blocks_json().into_iter().map(|b| json!({ "id": b.id, "state": b.state })).collect();
        // 拡張：ミュート中のトラック（ソロで聞こえないだけのものは含まない）
        let mut muted: Vec<&String> = self.muted.iter().collect();
        muted.sort();
        // 拡張：予約中の遷移。ステート名をブロック ID に直す。無名のステート（無音）へなら blockId は null
        let next = self.next.as_ref().map(|(name, at_beat)| {
            let id = name.as_ref().map(|name| {
                self.analysis
                    .blocks
                    .iter()
                    .find(|b| b.kind == ItemKind::State && b.name.as_deref() == Some(name))
                    .map(|b| b.id.clone())
                    .unwrap_or_else(|| name.clone())
            });
            json!({ "blockId": id, "atBeat": at_beat })
        });
        json!({ "type": "block/state", "docVersion": self.doc_version, "blocks": blocks, "solo": self.solo, "muted": muted, "next": next })
    }

    /// `sample("...")` のファイルがなければ警告を作る。探し方はエンジン（`BuildCtx::load_sample`）と同じで、
    /// 文書のフォルダからの相対パス、次にエンジンの作業フォルダからのパス
    fn sample_diagnostics(&self, doc_version: u64, doc_path: Option<&str>, only: Option<&[String]>) -> Vec<Diagnostic> {
        let base = doc_path.and_then(|p| std::path::Path::new(p).parent());
        // 文書の `samples:`（評価していなくても、書いてあるものを使って確かめる）
        let dirs: Vec<String> = self
            .analysis
            .blocks
            .iter()
            .filter_map(|b| match &b.decl {
                Some(session::ItemDecl::Samples(d)) => Some(d.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        let locator = stater_core::samples::SampleLocator::new(base.map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from(".")), dirs);
        let mut out = Vec::new();
        for b in self.analysis.blocks.iter().filter(|b| only.is_none_or(|ids| ids.contains(&b.id))) {
            for s in &b.samples {
                let problem = match locator.resolve(&s.path) {
                    Err(stater_core::samples::ResolveError::NoFile(p)) => {
                        let hint = if base.is_none() { " — save the document so relative paths resolve from its folder" } else { "" };
                        Some(format!("sample not found: '{}' (looked for {}){}; it will be silent", s.path, absolute(&p), hint))
                    }
                    Err(e) => Some(format!("{e}; it will be silent")),
                    // 評価のときだけ中身も読む（入力のたびには読まない）
                    Ok(p) if only.is_some() => stater_core::wav::load_wav(&p.to_string_lossy())
                        .err()
                        .map(|e| format!("cannot load sample '{}': {}; it will be silent", s.path, e)),
                    Ok(_) => None,
                };
                if let Some(message) = problem {
                    out.push(Diagnostic {
                        severity: Severity::Warning,
                        range: Range { from: s.start, to: s.end },
                        doc_version: Some(doc_version),
                        message,
                        code: None,
                        source: DiagSource::Parse,
                        block_id: Some(b.id.clone()),
                    });
                }
            }
        }
        out
    }

    fn parse_diagnostics(&self, doc_version: u64) -> Vec<Diagnostic> {
        self.analysis.diagnostics.iter().map(|d| to_lcp_diag(d, doc_version, DiagSource::Parse)).collect()
    }
}

fn to_lcp_diag(d: &session::Diag, doc_version: u64, source: DiagSource) -> Diagnostic {
    Diagnostic {
        severity: match d.severity {
            session::Severity::Error => Severity::Error,
            session::Severity::Warning => Severity::Warning,
        },
        range: Range { from: d.start, to: d.end },
        doc_version: Some(doc_version),
        message: d.message.clone(),
        code: None,
        source,
        block_id: d.block_id.clone(),
    }
}

fn absolute(p: &std::path::Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).display().to_string()
}

fn log_msg(level: &str, message: String) -> Value {
    json!({ "type": "log", "level": level, "message": message, "range": null, "docVersion": null })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert!(origin_allowed(None));
        assert!(origin_allowed(Some("tauri://localhost")));
        assert!(origin_allowed(Some("http://localhost:1420")));
        assert!(!origin_allowed(Some("https://example.com")));
        assert!(!origin_allowed(Some("http://localhost.evil.com")));
    }
}
