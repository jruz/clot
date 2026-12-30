use crate::model::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub args: Vec<Option<Value>>,
    pub body: Expr,
    pub locals: BTreeMap<String, Value>,
}
#[derive(Clone, Debug)]
pub struct HttpReply {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
}
#[derive(Clone, Debug, Default)]
pub struct Runtime {
    pub testing: bool,
    pub allowed: BTreeSet<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub script: String,
    pub deadline: Option<Instant>,
    pub cancelled: Arc<AtomicBool>,
    pub rules: Vec<Rule>,
    pub calls: Vec<(String, Vec<Value>)>,
    pub mocks: BTreeMap<String, (u8, String, String)>,
    pub http: BTreeMap<String, HttpReply>,
    pub blocked: BTreeSet<String>,
    pub overrides: BTreeMap<String, String>,
    pub hits: Option<BTreeSet<Span>>,
}
