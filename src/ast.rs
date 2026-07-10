use crate::lexer::TimeUnit;

#[derive(Debug, Clone)]
pub struct Program {
    pub tempo: f64,
    pub entry: Option<String>,
    pub lets: Vec<LetDecl>,
    pub fns: Vec<FnDecl>,
    pub buses: Vec<BusDecl>,
    pub states: Vec<StateDecl>,
    pub live_commands: Vec<LiveCommand>,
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
}

#[derive(Debug, Clone)]
pub enum LaneKind {
    Continuous(Pipeline),
    Triggered {
        pattern: PatternExpr,
        rate: (u32, u32),
        voice: Pipeline,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Pipeline(pub Vec<NodeExpr>);

#[derive(Debug, Clone)]
pub struct NodeExpr {
    pub namespace: Option<String>,
    pub name: String,
    pub args: Vec<Arg>,
    pub line: usize,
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PatternToken {
    Pitch(Pitch),
    Hit,
    Rest,
    Num(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pitch {
    pub midi: i32,
}

impl Pitch {
    pub fn hz(&self) -> f64 {
        crate::lexer::midi_to_hz(self.midi)
    }
}

#[derive(Debug, Clone)]
pub struct OnClause {
    pub condition: Expr,
    pub action: TransitionCall,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransitionCall {
    Goto { state: String, timing: Timing },
    Fadeto { state: String, time: TimeLit },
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
}

#[derive(Debug, Clone, Copy)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Neq,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct LiveCommand {
    pub line: usize,
    pub source_text: String,
    pub action: TransitionCall,
}
