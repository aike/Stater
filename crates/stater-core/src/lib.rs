//! Stater 言語処理系とサウンドエンジンのコア。
//!
//! オーディオデバイス・ファイル監視・端末などの入出力は持たない（それらは `stater` バイナリ側）。

pub mod dsp;
pub mod lang;
pub mod pattern;
pub mod runtime;
pub mod samples;
pub mod session;
pub mod transport;
pub mod wav;
