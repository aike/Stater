use crate::lang::lexer::TimeUnit;

/// ソース上の位置（バイト、半開区間）。
///
/// 定義の変更検出は `format!("{:?}")` の比較で行っているので、位置が変わっただけ
/// （上に行を足したなど）で「変更あり」にならないよう、Debug では何も出さない。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn shifted(self, offset: usize) -> Span {
        Span { start: self.start + offset, end: self.end + offset }
    }
}

impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("_")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobCurve {
    Lin,
    Exp,
}

/// `knob(value, min..max, curve, step: n, name: id)`（protocol.md §8 のコントロール）
#[derive(Clone)]
pub struct KnobExpr {
    /// コントロール ID。解析後に `session` が構文上の位置から決める（`name:` があればそれを使う）
    pub id: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub curve: KnobCurve,
    pub step: Option<f64>,
    pub name: Option<String>,
    /// `knob(...)` 全体
    pub span: Span,
    /// 値のリテラル（ノブ操作で書き換える部分）
    pub value_span: Span,
}

/// 値（ノブで変わる）と位置は Debug に出さない。値の変更は構造の変更ではない
impl std::fmt::Debug for KnobExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "knob({:?}, {}..{}, {:?}, step: {:?})", self.id, self.min, self.max, self.curve, self.step)
    }
}

/// `beat("x.x. x.xX", name: id)`：ボタンで編集できるステップ列（protocol.md §8 の beat コントロール）
#[derive(Clone)]
pub struct BeatExpr {
    /// コントロール ID。解析後に `session` が決める（既定は `<ステート>.<レーン>.pattern`）
    pub id: String,
    /// 各ステップ：0 = 休み、1 = 打つ、2 = アクセント
    pub steps: Vec<u8>,
    /// 区切り（空白・`|`）で分けたグループの長さ。表示用
    pub groups: Vec<usize>,
    pub name: Option<String>,
    /// `beat(...)` 全体
    pub span: Span,
    /// 文字列の中身（引用符を除く。ボタン操作で書き換える部分）
    pub value_span: Span,
}

/// ステップの中身と位置は Debug に出さない。長さが同じなら、中身の変更は構造の変更ではない
impl std::fmt::Debug for BeatExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "beat({:?}, {} steps)", self.id, self.steps.len())
    }
}

pub const BEAT_REST: u8 = 0;
pub const BEAT_HIT: u8 = 1;
pub const BEAT_ACCENT: u8 = 2;

/// `beat` の文字列を読む。`x` 打つ、`X` アクセント、`.` と `~` 休み、空白と `|` は区切り
pub fn parse_beat_steps(text: &str) -> Result<(Vec<u8>, Vec<usize>), String> {
    let mut steps = Vec::new();
    let mut groups = Vec::new();
    let mut run = 0;
    for c in text.chars() {
        let v = match c {
            'x' => BEAT_HIT,
            'X' => BEAT_ACCENT,
            '.' | '~' => BEAT_REST,
            ' ' | '|' | '\t' => {
                if run > 0 {
                    groups.push(run);
                    run = 0;
                }
                continue;
            }
            other => return Err(format!("invalid beat step '{}' (use x, X, . or ~; spaces and | separate groups)", other)),
        };
        steps.push(v);
        run += 1;
    }
    if run > 0 {
        groups.push(run);
    }
    if steps.is_empty() {
        return Err("beat needs at least one step".into());
    }
    Ok((steps, groups))
}

/// ステップ列を文字列にする（区切りなし。休みは `.`）
pub fn format_beat_steps(steps: &[u8]) -> String {
    steps
        .iter()
        .map(|s| match *s {
            BEAT_HIT => 'x',
            BEAT_ACCENT => 'X',
            _ => '.',
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Program {
    pub tempo: f64,
    pub entry: Option<String>,
    /// `samples: "dir", ...`：サンプルを探すフォルダ（文書のフォルダからの相対パス。samples.rs）
    pub sample_dirs: Vec<String>,
    pub lets: Vec<LetDecl>,
    pub fns: Vec<FnDecl>,
    pub buses: Vec<BusDecl>,
    pub states: Vec<StateDecl>,
    /// `def lane`（レーンのマクロ。lang/expand.rs で展開する。エンジンには渡らない）
    pub def_lanes: Vec<DefLaneDecl>,
}

/// `def lane 名前(引数 = 既定値, ...) { レーンの本体 }`（language.md §4.5）
#[derive(Debug, Clone)]
pub struct DefLaneDecl {
    pub name: String,
    pub params: Vec<DefParam>,
    /// 本体。引数を参照する式は `Expr::Ident(引数名)` のまま。`pattern:` `rate:` などに書いた引数は
    /// 仮の値を入れ、`bound_settings` に記録する
    pub body: LaneKind,
    /// (設定の名前, 引数名)：`pattern: notes` なら ("pattern", "notes")
    pub bound_settings: Vec<(String, String)>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct DefParam {
    pub name: String,
    pub default: Option<DefArg>,
}

/// マクロの引数の値：式か、パターン（`seq(...)` など）
#[derive(Debug, Clone)]
pub enum DefArg {
    Expr(Expr),
    Pattern(PatternExpr),
}

/// ステートの中の `lane 名前` / `lane 名前(...)` / `lane レーン名 = 名前(...)`
#[derive(Debug, Clone)]
pub struct DefUse {
    pub def: String,
    pub args: Vec<(String, DefArg)>,
}

#[derive(Debug, Clone)]
pub struct LetDecl {
    pub name: String,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub params: Vec<String>,
    pub body: Pipeline,
}

#[derive(Debug, Clone)]
pub struct BusDecl {
    pub name: String,
    pub body: Pipeline,
}

#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    pub tempo: Option<f64>,
    pub loop_bars: u32,
    pub lanes: Vec<LaneDecl>,
    pub on_clauses: Vec<OnClause>,
}

#[derive(Debug, Clone)]
pub struct LaneDecl {
    pub name: String,
    pub kind: LaneKind,
    /// `def lane` から展開したレーンなら、その名前（エラーメッセージ用）
    pub from_def: Option<String>,
    /// `lane` から閉じ括弧まで
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum LaneKind {
    Continuous(Pipeline),
    Triggered {
        pattern: PatternExpr,
        rate: (u32, u32),
        /// `poly:` `mono:` `glide:` `gate:`（ボイスの管理。language.md §5.1.3）
        opts: VoiceOpts,
        voice: Pipeline,
        /// `pattern: ... |> meter.keys()`：鳴らした音を鍵盤で見せる（language.md §6.2）
        keys: Option<NodeExpr>,
        /// `seed:`：パターンの乱数の種（choice・prob・pick など）。省略すると 0
        seed: Option<Box<Expr>>,
    },
    /// `def lane` の呼び出し（展開前）。展開すると Continuous か Triggered になる
    Use(DefUse),
}

/// トリガーレーンのボイスの管理
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceOpts {
    /// 同時に鳴らせるボイスの数。超えたら一番古いボイスを短いフェードで止める
    pub poly: u32,
    /// 1 音ずつ鳴らす。前の音が鳴っている間の次の音は、ボイスを使い回す（レガート）
    pub mono: bool,
    /// mono のとき、前の音の高さから滑らかに移す時間（秒）
    pub glide: f64,
    /// 1 ステップのうち鍵盤を押している割合（エンベロープのリリースが始まるまで）
    pub gate: f64,
    /// 音名のないステップ（x など）で `note` に使う音。`voice` を省略したレーンだけ A4
    pub hit_note: Option<i32>,
}

impl Default for VoiceOpts {
    fn default() -> Self {
        VoiceOpts { poly: 16, mono: false, glide: 0.0, gate: 1.0, hit_note: None }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Pipeline(pub Vec<NodeExpr>);

#[derive(Debug, Clone)]
pub struct NodeExpr {
    pub namespace: Option<String>,
    pub name: String,
    pub args: Vec<Arg>,
    pub line: usize,
    /// ノードの呼び出し全体（`meter.level()` などをエディタが置き換える範囲）
    pub span: Span,
    /// メーターの ID。解析後に `session` が構文上の位置から決める（メーター以外は空）
    pub tag: String,
}

#[derive(Debug, Clone)]
pub enum Arg {
    Positional(Expr),
    Named(String, Expr),
}

#[derive(Debug, Clone)]
pub enum PatternExpr {
    Seq(Vec<PatternToken>),
    Euclidean { hits: u32, steps: u32, rotate: u32 },
    Choice(Vec<PatternToken>),
    Prob(f64, Box<PatternExpr>),
    Beat(Box<BeatExpr>),
    /// `let` の名前を含む seq / choice。ステートを評価するときに名前を値に置き換え、Seq / Choice か Dynamic になる
    Pending { choice: bool, items: Vec<PatItem> },
    /// 乱数を使うリストの関数を含む seq / choice。loop の頭ごとに、レーンの seed で計算し直す
    Dynamic { choice: bool, items: Vec<PatItem> },
    /// `pattern:` を省略したとき：小節の頭で 1 回（ステップ数はレーンの `rate` から決まる）
    Downbeat,
}

/// 名前を置き換える前のパターンの要素
#[derive(Debug, Clone)]
pub enum PatItem {
    Tok(PatternToken),
    /// 音のリスト：1 音ずつ並ぶ
    Notes(Vec<i32>),
    /// `let` の名前（音・音のリスト・和音）
    Name(String, Span),
    /// `<...>`：中身をまとめた 1 つの和音
    Pack(Vec<PatItem>, Span),
    /// `[...]`：リスト（並びの中では 1 つずつ並ぶ）
    List(Vec<PatItem>),
    /// `pick(list, 4)` などのリストの関数（language.md §5.2.3）。`args` はリストの引数、`num` は整数の引数
    Func { f: crate::lang::lists::ListFn, args: Vec<PatItem>, num: i64, span: Span },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PatternToken {
    Pitch(Pitch),
    Hit,
    Rest,
    Num(f64),
    /// `<...>`：同時に鳴らす音（低い順、重なりなし）
    Chord(Chord),
}

/// 和音の音の数の上限
pub const CHORD_MAX: usize = 16;

/// 同時に鳴らす音。パターンの値はオーディオスレッドで毎ステップ複製するので、固定長にしてある
#[derive(Clone, Copy, PartialEq)]
pub struct Chord {
    notes: [i16; CHORD_MAX],
    len: u8,
}

impl Chord {
    /// 低い順に並べ、重なりを除く。多すぎれば None
    pub fn new(midi: &[i32]) -> Option<Chord> {
        let mut v: Vec<i32> = midi.to_vec();
        v.sort_unstable();
        v.dedup();
        if v.is_empty() || v.len() > CHORD_MAX {
            return None;
        }
        let mut notes = [0i16; CHORD_MAX];
        for (n, m) in notes.iter_mut().zip(&v) {
            *n = *m as i16;
        }
        Some(Chord { notes, len: v.len() as u8 })
    }
    pub fn pitches(&self) -> impl Iterator<Item = Pitch> + '_ {
        self.notes[..self.len as usize].iter().map(|m| Pitch { midi: *m as i32 })
    }
    pub fn highest(&self) -> Pitch {
        Pitch { midi: self.notes[self.len as usize - 1] as i32 }
    }
}

impl std::fmt::Debug for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.pitches().map(|p| p.midi)).finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pitch {
    pub midi: i32,
}

impl Pitch {
    pub fn hz(&self) -> f64 {
        crate::lang::lexer::midi_to_hz(self.midi)
    }
}

#[derive(Debug, Clone)]
pub struct OnClause {
    pub condition: Expr,
    pub action: TransitionCall,
    pub line: usize,
}

/// 無名のステート（無音）の別名。`fadeto(void)` は `fadeto()`、`goto(void)` は `goto()` と同じで、
/// `entry: void` なら何も鳴らさずに始める。ステートの名前には使えない
pub const VOID: &str = "void";

#[derive(Debug, Clone, PartialEq)]
pub enum TransitionCall {
    /// `state` が None なら、無名のステート（無音）へ：鳴っている音を自然にリリースさせて止まる
    Goto { state: Option<String>, timing: Timing },
    /// `state` が None なら、無名のステート（無音）へ：フェードアウトして止まる
    Fadeto { state: Option<String>, time: TimeLit },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Timing {
    LoopEnd,
    Bar,
    Immediate,
}

impl Default for Timing {
    fn default() -> Self {
        Timing::LoopEnd
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeLit {
    pub value: f64,
    pub unit: TimeUnit,
}

impl Default for TimeLit {
    fn default() -> Self {
        TimeLit { value: 4.0, unit: TimeUnit::Bars }
    }
}

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Pitch(Pitch),
    Time(TimeLit),
    Rate(u32, u32),
    Ident(String),
    Member(Box<Expr>, String),
    Node(NodeExpr),
    List(Vec<Expr>),
    BinOp(Box<Expr>, BinOp, Box<Expr>),
    UnaryNot(Box<Expr>),
    Neg(Box<Expr>),
    Knob(Box<KnobExpr>),
    /// 音・リスト・和音・リストの関数（`let` の値として。§5.2.2）
    Notes(Vec<PatItem>),
}

#[derive(Debug, Clone, Copy)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    /// `%`（余り。負にならない）
    Mod,
    Eq,
    Neq,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
}

