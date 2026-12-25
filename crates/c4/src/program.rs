//! Programming beyond plain device commands: conditionals (If), loops (While), Else, Delay,
//! Stop, Break, comments, variables and the AND/OR parts of an If's test — the code item
//! kinds, the `cmdcond` XML Director takes for each, the line text Composer stores, and where
//! in a script each may go.
//!
//! Formats are checked against the 3.3.3 Virtual Director, which stores them verbatim and
//! answers `EnableCodeItem`/`MoveCodeItem`/`UpdateCodeItemCommand`/`AddCodeItemToExpression`
//! as noted below. Not here: conditionals on Device/Room/Media/Color variables, and the
//! value-taking conditionals of Control4's built-in proxies (see [`shape`]).

use serde::{Deserialize, Serialize};

use crate::director::{Catalog, ConditionalDef, PropertyDef};
use crate::model::{CodeItem, Project};
use crate::ops::{CodeParam, Op};
use crate::xml::escape;

/// Director's code item types.
pub mod kind {
    pub const COMMAND: u32 = 1;
    pub const CONDITIONAL: u32 = 2;
    pub const LOOP: u32 = 3;
    /// A sibling right after its If; the else-branch is its children.
    pub const ELSE: u32 = 4;
    pub const COMMENT: u32 = 5;
    /// AND/OR in an If's test (its `<expression>`).
    pub const OPERATOR: u32 = 6;
}

/// The device id Composer files Else, Delay, Stop, Break and comments under (no real item).
pub const SYSTEM_DEVICE: u32 = 100000;
/// The Variables agent, which owns the project's own (user) variables.
pub const VARIABLES_AGENT: u32 = 100001;

/// A comparison. Drivers get it as `LOGIC` (`EQUAL`…); variables as `==`… (both Composer's).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Logic {
    #[serde(alias = "==", alias = "=")]
    Equal,
    #[serde(alias = "!=")]
    NotEqual,
    #[serde(alias = "<")]
    LessThan,
    #[serde(alias = "<=")]
    LessThanOrEqual,
    #[serde(alias = ">")]
    GreaterThan,
    #[serde(alias = ">=")]
    GreaterThanOrEqual,
}

impl Logic {
    pub const ALL: [Logic; 6] =
        [Logic::Equal, Logic::NotEqual, Logic::LessThan, Logic::LessThanOrEqual, Logic::GreaterThan, Logic::GreaterThanOrEqual];
    pub const EQUALITY: [Logic; 2] = [Logic::Equal, Logic::NotEqual];

    /// What a driver's `TestCondition` gets as `tParams.LOGIC`.
    pub fn driver(self) -> &'static str {
        match self {
            Logic::Equal => "EQUAL",
            Logic::NotEqual => "NOT_EQUAL",
            Logic::LessThan => "LESS_THAN",
            Logic::LessThanOrEqual => "LESS_THAN_OR_EQUAL",
            Logic::GreaterThan => "GREATER_THAN",
            Logic::GreaterThanOrEqual => "GREATER_THAN_OR_EQUAL",
        }
    }
    /// The `name` of a variable `<deviceconditional>`.
    pub fn symbol(self) -> &'static str {
        match self {
            Logic::Equal => "==",
            Logic::NotEqual => "!=",
            Logic::LessThan => "<",
            Logic::LessThanOrEqual => "<=",
            Logic::GreaterThan => ">",
            Logic::GreaterThanOrEqual => ">=",
        }
    }
    /// How a driver conditional's LOGIC reads in the line ("Greater Than").
    pub fn words(self) -> &'static str {
        match self {
            Logic::Equal => "Equal To",
            Logic::NotEqual => "Not Equal To",
            Logic::LessThan => "Less Than",
            Logic::LessThanOrEqual => "Less Than Or Equal To",
            Logic::GreaterThan => "Greater Than",
            Logic::GreaterThanOrEqual => "Greater Than Or Equal To",
        }
    }
    /// How a variable comparison reads ("GREATER THAN").
    fn var_words(self) -> String {
        self.words().to_uppercase()
    }
}

/// A variable, by the device that owns it and its id (get_variables lists them).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct VarRef {
    pub device: u32,
    pub id: u32,
}

/// What an If or While tests.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    /// One of a device's conditionals (get_item lists them under `conditionals`, with the
    /// comparisons and parameters each takes).
    Device {
        target: u32,
        name: String,
        #[serde(default)]
        logic: Option<Logic>,
        /// Usually one, `VALUE`.
        #[serde(default)]
        params: Vec<CodeParam>,
    },
    /// A variable compared with a value (`true`/`false` for a Boolean) or with another variable.
    Variable {
        variable: VarRef,
        #[serde(default = "equal")]
        logic: Logic,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        other: Option<VarRef>,
        /// The variable's type, looked up when the change is proposed.
        #[serde(default, skip_serializing_if = "is_zero")]
        #[schemars(skip)]
        var_type: u32,
    },
}

fn equal() -> Logic {
    Logic::Equal
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Composer's programming controls that aren't about a device.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    /// Wait before the next line.
    Delay { ms: u32 },
    /// Stop running this event's script (Composer's Stop).
    Stop,
    /// Leave the innermost While loop (Composer's Break).
    Break,
    /// A note in the script; Director doesn't run it.
    Comment { text: String },
}

/// What a variable line does to its variable.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VarAction {
    /// Set it to a value (`true`/`false` for a Boolean).
    Set { value: String },
    /// Set it to another variable's value.
    Copy { from: VarRef },
    /// Flip a Boolean.
    Toggle,
    Add { value: String },
    Subtract { value: String },
    Multiply { value: String },
    Divide { value: String },
    /// A random number between `min` and `max`.
    Random { min: String, max: String },
}

/// How an AND/OR part joins its test on to the ones before it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Joiner {
    #[serde(alias = "AND")]
    And,
    #[serde(alias = "OR")]
    Or,
}

impl Joiner {
    /// The operator's text, as Director stores it.
    pub fn word(self) -> &'static str {
        match self {
            Joiner::And => "AND",
            Joiner::Or => "OR",
        }
    }

    /// What a stored AND/OR part says (`None` for any other item).
    pub fn of(ci: &CodeItem) -> Option<Self> {
        if ci.kind != kind::OPERATOR {
            return None;
        }
        [Joiner::And, Joiner::Or].into_iter().find(|j| ci.display.trim().eq_ignore_ascii_case(j.word()))
    }
}

/// What a line is changed into (`edit_code`): an add op's own terms, without a place.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum LineSpec {
    /// A device command, as `add_code` takes it (`display` with NAME for the target).
    AddCode {
        target: u32,
        command: String,
        #[serde(default)]
        params: Vec<CodeParam>,
        display: String,
    },
    /// A test, as `add_conditional` takes it; an If stays an If, a While a While. For an
    /// AND/OR part's test, the test it becomes (`loop` false).
    AddConditional {
        #[serde(default)]
        r#loop: bool,
        condition: Condition,
        #[serde(default)]
        display: String,
    },
    /// A Delay, Stop, Break or comment.
    AddControl { control: Control },
    /// A variable change, as `add_variable_command` takes it.
    AddVariableCommand {
        variable: VarRef,
        action: VarAction,
        #[serde(default)]
        display: String,
        #[serde(default, skip_serializing_if = "is_zero")]
        #[schemars(skip)]
        var_type: u32,
    },
    /// An AND or OR part of an If's test, flipped to `operator`.
    Operator { operator: Joiner },
    /// A line as it was stored, put back by an undo; never taken from outside.
    #[serde(skip_deserializing)]
    #[schemars(skip)]
    Stored { kind: u32, device: u32, display: String, cmdcond: String },
}

impl LineSpec {
    /// The add op that makes this line at the top of `device`'s `event`, to complete and check
    /// it (`None` for an AND/OR or a stored line, which no add op makes).
    pub fn to_op(&self, device: u32, event: u32) -> Option<Op> {
        let (parent, before) = (0, 0);
        Some(match self.clone() {
            LineSpec::AddCode { target, command, params, display } => Op::AddCode { device, event, parent, before, target, command, params, display },
            LineSpec::AddConditional { r#loop, condition, display } => Op::AddConditional { device, event, parent, before, r#loop, condition, display },
            LineSpec::AddControl { control } => Op::AddControl { device, event, parent, before, control },
            LineSpec::AddVariableCommand { variable, action, display, var_type } => {
                Op::AddVariableCommand { device, event, parent, before, variable, action, display, var_type }
            }
            LineSpec::Operator { .. } | LineSpec::Stored { .. } => return None,
        })
    }

    fn from_op(op: Op) -> Option<Self> {
        Some(match op {
            Op::AddCode { target, command, params, display, .. } => LineSpec::AddCode { target, command, params, display },
            Op::AddConditional { r#loop, condition, display, .. } => LineSpec::AddConditional { r#loop, condition, display },
            Op::AddControl { control, .. } => LineSpec::AddControl { control },
            Op::AddVariableCommand { variable, action, display, var_type, .. } => LineSpec::AddVariableCommand { variable, action, display, var_type },
            _ => return None,
        })
    }

    /// The line as Director stores it: (kind, the device it's filed under, text, `cmdcond`).
    pub fn parts(&self) -> (u32, u32, String, String) {
        match self {
            LineSpec::AddCode { target, command, params, display } => (kind::COMMAND, *target, display.clone(), crate::ops::line_command(command, params)),
            LineSpec::AddConditional { r#loop, condition, display } => {
                let shown = if display.is_empty() { condition.display(if *r#loop { "While" } else { "If" }, None) } else { display.clone() };
                (if *r#loop { kind::LOOP } else { kind::CONDITIONAL }, condition.device(), shown, condition.xml())
            }
            LineSpec::AddControl { control } => {
                let (k, display, xml) = control.parts();
                (k, SYSTEM_DEVICE, display, xml)
            }
            LineSpec::AddVariableCommand { variable, action, display, var_type } => {
                let shown = if display.is_empty() { action.display(variable, *var_type) } else { display.clone() };
                (kind::COMMAND, variable.device, shown, action.xml(variable, *var_type))
            }
            LineSpec::Operator { operator } => (kind::OPERATOR, SYSTEM_DEVICE, operator.word().into(), String::new()),
            LineSpec::Stored { kind, device, display, cmdcond } => (*kind, *device, display.clone(), cmdcond.clone()),
        }
    }
}

/// Variable types programming can use.
pub mod var_type {
    pub const STRING: u32 = 1;
    pub const NUMBER: u32 = 2;
    pub const FLOAT: u32 = 3;
    pub const BOOLEAN: u32 = 4;
    pub fn label(t: u32) -> &'static str {
        match t {
            STRING => "String",
            NUMBER => "Number",
            FLOAT => "Float",
            BOOLEAN => "Boolean",
            5 => "Level",
            6 => "State",
            7 => "Date",
            8 => "Time",
            9 => "Room",
            10 => "Media",
            11 => "List",
            12 => "ULONG",
            13 => "XML",
            14 => "Device",
            15 => "Color",
            _ => "Unknown",
        }
    }
    /// Whether openComposer can program it (the four Composer's simple controls handle).
    pub fn programmable(t: u32) -> bool {
        matches!(t, STRING | NUMBER | FLOAT | BOOLEAN)
    }
    /// The `type` Composer writes on a variable line's `<param>`.
    pub(crate) fn xml(t: u32) -> &'static str {
        match t {
            STRING => "string",
            FLOAT => "floatingpoint",
            _ => "int",
        }
    }
}

/// The types Composer offers for a new project variable. Director stores whatever `type` it
/// is sent (99 included, checked on a 3.4.3 controller), so only these are let through.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VariableKind {
    Boolean,
    Color,
    Device,
    Float,
    Number,
    String,
}

impl VariableKind {
    pub fn code(self) -> u32 {
        match self {
            Self::Boolean => var_type::BOOLEAN,
            Self::Color => 15,
            Self::Device => 14,
            Self::Float => var_type::FLOAT,
            Self::Number => var_type::NUMBER,
            Self::String => var_type::STRING,
        }
    }

    pub fn from_code(t: u32) -> Option<Self> {
        [Self::Boolean, Self::Color, Self::Device, Self::Float, Self::Number, Self::String].into_iter().find(|k| k.code() == t)
    }

    /// The value a new variable starts with, checked against its type. Without one, a
    /// Number, Float or Boolean starts at 0 (what the project stores for one Composer made;
    /// never empty: Director stores an empty Number, and Composer's Variables view then
    /// fails to show the list) and the rest empty. Color and Device values have a format of their own we haven't
    /// seen stored, so they start empty and take no value here.
    pub fn initial_value(self, value: Option<&str>) -> Result<String, String> {
        let v = value.map(str::trim);
        match (self, v) {
            (Self::String, _) => Ok(value.unwrap_or_default().to_string()),
            (Self::Number | Self::Float | Self::Boolean, None | Some("")) => Ok("0".into()),
            // The same check as a line that sets or tests one (`variable_value`).
            (Self::Number | Self::Float | Self::Boolean, Some(v)) => variable_value(self.code(), v),
            (Self::Color | Self::Device, None | Some("")) => Ok(String::new()),
            (Self::Color | Self::Device, Some(_)) => {
                Err(format!("a new {} variable starts empty; set its value afterwards", var_type::label(self.code())))
            }
        }
    }
}

/// Where programming uses a variable: lines under its own change event, and lines elsewhere
/// that test or set it, on either side of a comparison or a copy. Each as `(device, event)`.
/// A line is found by its `#!` template (`VNAME:d,v`, `COMP_VNAME` included), or by its
/// `cmdcond`, for lines whose text was given by the caller or predates the templates: the
/// variable it acts on (`owneridtype="variable" owneriditem="v"`, filed under the variable's
/// device) or the one it compares or copies from (`deviceid`/`variableid` params).
pub fn variable_uses(p: &Project, v: VarRef) -> Vec<(u32, u32)> {
    let named = [format!("VNAME:{},{}", v.device, v.id), format!("VAR:{},{}", v.device, v.id)];
    let param = format!(r#"<param name="deviceid" type="int">{}</param><param name="variableid" type="int">{}</param>"#, v.device, v.id);
    // The closing quote ends the id, so 946 doesn't match 9460.
    let owner = format!(r#"owneridtype="variable" owneriditem="{}""#, v.id);
    let uses = |lines: &[CodeItem]| -> bool {
        fn walk(lines: &[CodeItem], hit: &dyn Fn(&CodeItem) -> bool) -> bool {
            lines.iter().any(|l| hit(l) || walk(&l.expression, hit) || walk(&l.children, hit))
        }
        walk(lines, &|l: &CodeItem| {
            let ends = |s: &str| l.display.match_indices(s).any(|(i, _)| !l.display[i + s.len()..].starts_with(|c: char| c.is_ascii_digit()));
            named.iter().any(|n| ends(n)) || l.cmdcond.contains(&param) || (l.device == v.device && l.cmdcond.contains(&owner))
        })
    };
    let mut out = Vec::new();
    for (k, code) in &p.programming {
        let Some((d, e)) = k.split_once(':').and_then(|(d, e)| Some((d.parse().ok()?, e.parse().ok()?))) else { continue };
        let own = d == v.device && e == v.id && !code.is_empty();
        if own || uses(code) {
            out.push((d, e));
        }
    }
    out
}

/// What a project variable's change event is called (its event id is the variable's id).
pub fn variable_event_name(p: &Project, device: u32, event: u32) -> Option<String> {
    if device != VARIABLES_AGENT {
        return None;
    }
    let v = p.variables.iter().find(|v| v.device == device && v.id == event)?;
    Some(format!("When the variable {} changes", v.name))
}

// ---- driver conditionals -------------------------------------------------------------------

/// What a conditional takes in programming: the comparisons on offer and its parameters.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shape {
    pub logic: Vec<Logic>,
    pub params: Vec<PropertyDef>,
    /// Why openComposer can't add it, when it can't.
    pub unsupported: Option<String>,
}

fn param(name: &str, prop_type: &str) -> PropertyDef {
    PropertyDef { name: name.into(), prop_type: prop_type.into(), ..Default::default() }
}

/// The words of a description template that stand for values (`INTEGER`, `STRING`, `BTN_NAME`…).
fn macros(description: &str) -> Vec<&str> {
    description
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| w.len() > 2 && w.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()))
        .filter(|w| *w != "NAME")
        .collect()
}

/// A conditional's comparisons and parameters. DriverWorks drivers declare a `<type>`
/// (SIMPLE, BOOL, NUMBER, STRING, LIST, ROOM, DEVICE) and get `LOGIC`/`VALUE` in
/// `TestCondition`. Control4's built-in proxies declare none; Composer hard-codes their
/// editors, so only the ones without values (LOAD_ON "NAME is on") can be added here.
/// ponytail: proxy conditionals with values (light_v2 IS_BRIGHTNESS_CURRENT, a TV's input) are
/// listed but refused; the upgrade is their parameter names, read back from a project on one of
/// our own controllers where such a line exists.
/// Conditionals Composer offers on Control4's built-in proxies that their definitions don't list,
/// each as Composer was seen sending it on a Control4 controller. Only those seen are here; the
/// rest stay refused rather than guessed.
pub fn builtin_conditionals(d: &crate::director::DeviceInfo) -> Vec<ConditionalDef> {
    let builtin = |name: &str, description: &str, params: &[&str]| ConditionalDef {
        name: name.into(),
        kind: "BUILTIN".into(),
        description: description.into(),
        builtin_params: params.iter().map(|p| p.to_string()).collect(),
        ..Default::default()
    };
    if d.manufacturer == "Control4" && d.model == "ThermostatV2" {
        // `<deviceconditional><name>IF_HVAC_MODE</name><params><param><name>MODE</name>
        // <value type="STRING"><static>Heat</static>…`, displayed "If the HVAC mode on NAME is Heat".
        vec![builtin("IF_HVAC_MODE", "the HVAC mode on NAME is MODE", &["MODE"])]
    } else {
        vec![]
    }
}

/// Events Composer offers on Control4's built-in proxies that Director doesn't list: `GetItems`
/// leaves such a proxy's `<events>` empty (and `GET_EVENTS` answers with the driver's own),
/// yet programming under these ids is stored and runs. Keyed by the proxy's driver file. Each
/// was measured on a Control4 controller by a rule under every id, fired by the lock's own
/// notices; Director stores no names for them, so the names are the ones Composer shows.
pub fn builtin_proxy_events(driver: &str) -> &'static [(u32, &'static str)] {
    match driver.to_ascii_lowercase().as_str() {
        // lock.c4i (measured on OS 3.4): 1/2 on every change to locked/unlocked; 3/4 when the
        // driver says the change was manual (LOCK_STATUS_CHANGED MANUAL true), 5/6 when it
        // wasn't (false or left out); 7 on a change to fault; 8-10 on each BATTERY_STATUS_CHANGED.
        // A status that doesn't change fires nothing.
        "lock.c4i" => &[
            (1, "Locked"),
            (2, "Unlocked"),
            (3, "Locked Manually"),
            (4, "Unlocked Manually"),
            (5, "Locked Proxy"),
            (6, "Unlocked Proxy"),
            (7, "Fault"),
            (8, "Battery Normal"),
            (9, "Battery Warning"),
            (10, "Battery Critical"),
        ],
        _ => &[],
    }
}

pub fn shape(def: &ConditionalDef) -> Shape {
    let value = |t: &str| {
        let mut p = param("VALUE", t);
        p.minimum = def.minimum.clone();
        p.maximum = def.maximum.clone();
        p
    };
    let unsupported = |why: String| Shape { unsupported: Some(why), ..Default::default() };
    if def.name.trim().is_empty() {
        return unsupported(format!(
            "“{}” is one of Control4's built-in conditionals that Director knows by number only; openComposer can't add it yet",
            def.description
        ));
    }
    match def.kind.as_str() {
        "SIMPLE" => Shape::default(),
        "BUILTIN" => Shape { params: def.builtin_params.iter().map(|n| param(n, "STRING")).collect(), ..Default::default() },
        "BOOL" | "BOOLEAN" => {
            let mut p = param("VALUE", "LIST");
            p.items = vec![def.true_text.clone().unwrap_or_else(|| "True".into()), def.false_text.clone().unwrap_or_else(|| "False".into())];
            Shape { params: vec![p], ..Default::default() }
        }
        "NUMBER" => Shape { logic: Logic::ALL.to_vec(), params: vec![value("INTEGER")], unsupported: None },
        "STRING" => Shape { logic: Logic::EQUALITY.to_vec(), params: vec![value("STRING")], unsupported: None },
        "LIST" => {
            let mut p = value("LIST");
            p.items = def.items.clone();
            Shape { logic: Logic::EQUALITY.to_vec(), params: vec![p], unsupported: None }
        }
        "ROOM" => Shape { logic: Logic::EQUALITY.to_vec(), params: vec![value("ROOM")], unsupported: None },
        "DEVICE" => Shape { logic: Logic::EQUALITY.to_vec(), params: vec![value("DEVICE")], unsupported: None },
        "" => {
            let m = macros(&def.description);
            if m.is_empty() {
                Shape::default()
            } else {
                unsupported(format!(
                    "“{}” takes values ({}) that Control4's built-in proxy expects in a form openComposer doesn't know yet",
                    def.description,
                    m.join(", ")
                ))
            }
        }
        other => unsupported(format!("conditional type {other} isn't supported yet")),
    }
}

/// The macro in a typed conditional's description that its VALUE fills in.
fn value_macro(description: &str) -> Option<&str> {
    ["INTEGER", "NUMBER", "STRING", "DEVICE", "ROOM", "VALUE"].into_iter().find(|m| macros(description).contains(m))
}

impl Condition {
    /// The device the line is about (`idcmdconddevice`): the target, or the variable's owner.
    pub fn device(&self) -> u32 {
        match self {
            Condition::Device { target, .. } => *target,
            Condition::Variable { variable, .. } => variable.device,
        }
    }

    /// The `cmdcond` Director stores and evaluates.
    pub fn xml(&self) -> String {
        match self {
            Condition::Device { name, logic, params, .. } => {
                let mut x = format!(r#"<deviceconditional owneridtype="" owneriditem="-1"><name>{}</name>"#, escape(name));
                if let Some(l) = logic {
                    x.push_str(&format!("<conditional>{}</conditional>", l.driver()));
                }
                if !params.is_empty() {
                    x.push_str("<params>");
                    for p in params {
                        x.push_str(&format!(
                            r#"<param><name>{}</name><value type="{}"><static>{}</static></value></param>"#,
                            escape(&p.name),
                            escape(&p.r#type),
                            escape(&p.value)
                        ));
                    }
                    x.push_str("</params>");
                }
                x.push_str("</deviceconditional>");
                x
            }
            Condition::Variable { variable, logic, value, other, var_type } => {
                let t = var_type::xml(*var_type);
                let body = match other {
                    Some(o) => var_ref_params(t, o),
                    None => format!(r#"<param name="value" type="{t}">{}</param>"#, escape(value.as_deref().unwrap_or_default())),
                };
                format!(
                    r#"<deviceconditional owneridtype="variable" owneriditem="{}" name="{}">{body}</deviceconditional>"#,
                    variable.id,
                    escape(logic.symbol())
                )
            }
        }
    }

    /// The line as Composer stores it: "If NAME is on", or a `#!` template for a variable.
    /// `def` is the device conditional's definition (its description is the template). With
    /// no `word`, the test alone ("NAME is on"), as an AND/OR part stores it.
    pub fn display(&self, word: &str, def: Option<&ConditionalDef>) -> String {
        let lead = |t: String| if word.is_empty() { t } else { format!("{word} {t}") };
        match self {
            Condition::Device { name, logic, params, .. } => {
                let mut t = def.map(|d| d.description.trim().to_string()).filter(|d| !d.is_empty()).unwrap_or_else(|| format!("NAME {name}"));
                if let Some(l) = logic {
                    t = replace_word(&t, "LOGIC", l.words());
                }
                let typed = def.is_some_and(|d| !d.kind.is_empty());
                for p in params {
                    let key = if typed && p.name == "VALUE" { value_macro(&t).unwrap_or("VALUE").to_string() } else { p.name.clone() };
                    t = replace_word(&t, &key, &p.value);
                }
                lead(t)
            }
            Condition::Variable { variable, logic, value, other, var_type } => {
                let me = vname(variable);
                match other {
                    Some(o) => encode(
                        &lead(format!("{{VNAME}} is {} the value in {{COMP_VNAME}}", logic.var_words())),
                        &[("VNAME", me), ("COMP_VNAME", vname(o))],
                    ),
                    None if *var_type == var_type::BOOLEAN => {
                        let truth = if value.as_deref() == Some("1") { "True" } else { "False" };
                        encode(&lead(format!("{{VNAME}} is {truth}")), &[("VNAME", me)])
                    }
                    None => encode(&lead(format!("{{VNAME}} {} {}", logic.var_words(), value.as_deref().unwrap_or_default())), &[("VNAME", me)]),
                }
            }
        }
    }
}

fn var_ref_params(t: &str, o: &VarRef) -> String {
    format!(
        r#"<param name="variable" type="{t}" /><param name="deviceid" type="int">{}</param><param name="variableid" type="int">{}</param>"#,
        o.device, o.id
    )
}

/// Replace `word` where it stands alone (so NAME doesn't hit BTN_NAME).
fn replace_word(s: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(word) {
        let before_ok = rest[..i].chars().last().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let after = &rest[i + word.len()..];
        let after_ok = after.chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        out.push_str(&rest[..i]);
        out.push_str(if before_ok && after_ok { with } else { word });
        rest = after;
    }
    out.push_str(rest);
    out
}

// ---- control lines and variable commands ---------------------------------------------------

impl Control {
    /// (kind, display, cmdcond), as Composer's palette makes them.
    pub fn parts(&self) -> (u32, String, String) {
        match self {
            Control::Delay { ms } => {
                let (n, unit) = if *ms >= 60_000 && ms % 60_000 == 0 {
                    (ms / 60_000, "minute")
                } else if *ms >= 1000 && ms % 1000 == 0 {
                    (ms / 1000, "second")
                } else {
                    (*ms, "millisecond")
                };
                let display = format!("delay {n} {unit}{}", if n == 1 { "" } else { "s" });
                let xml = format!(
                    r#"<devicecommand><command>DELAY</command><params><param><name>time</name><value type="INT"><static>{ms}</static></value></param></params></devicecommand>"#
                );
                (kind::COMMAND, display, xml)
            }
            Control::Stop => (kind::COMMAND, "Stop".into(), "<devicecommand><command>RETURN</command></devicecommand>".into()),
            Control::Break => (kind::COMMAND, "Break".into(), "<devicecommand><command>BREAK</command></devicecommand>".into()),
            Control::Comment { text } => (kind::COMMENT, text.clone(), String::new()),
        }
    }
}

impl VarAction {
    fn op_name(&self) -> &'static str {
        match self {
            VarAction::Set { .. } | VarAction::Copy { .. } => "=",
            VarAction::Toggle => "toggle",
            VarAction::Add { .. } => "+",
            VarAction::Subtract { .. } => "-",
            VarAction::Multiply { .. } => "*",
            VarAction::Divide { .. } => "/",
            VarAction::Random { .. } => "rand",
        }
    }

    /// The `cmdcond` of a line that changes `var` (of type `t`).
    pub fn xml(&self, var: &VarRef, t: u32) -> String {
        let ty = var_type::xml(t);
        let body = match self {
            VarAction::Toggle => String::new(),
            VarAction::Copy { from } => var_ref_params(ty, from),
            VarAction::Random { min, max } => format!(r#"<param name="value" type="{ty}">{}, {}</param>"#, escape(min), escape(max)),
            VarAction::Set { value } | VarAction::Add { value } | VarAction::Subtract { value } | VarAction::Multiply { value } | VarAction::Divide { value } => {
                format!(r#"<param name="value" type="{ty}">{}</param>"#, escape(value))
            }
        };
        format!(r#"<devicecommand owneridtype="variable" owneriditem="{}" name="{}">{body}</devicecommand>"#, var.id, escape(self.op_name()))
    }

    /// The line as Composer stores it (a `#!` template naming the variable).
    pub fn display(&self, var: &VarRef, t: u32) -> String {
        let me = || vec![("VNAME", vname(var))];
        match self {
            VarAction::Set { value } if t == var_type::BOOLEAN => {
                encode(&format!("{{VNAME}} = {}", if value == "1" { "True" } else { "False" }), &me())
            }
            VarAction::Set { value } => encode(&format!("{{VNAME}} = {value}"), &me()),
            VarAction::Copy { from } => encode("Set {VNAME} to the value of {SRC_VNAME}", &[("VNAME", vname(var)), ("SRC_VNAME", vname(from))]),
            VarAction::Toggle => encode("Toggle {VNAME}", &me()),
            VarAction::Random { min, max } => encode(&format!("{{VNAME}} = Random Number Between {min} and {max}"), &me()),
            VarAction::Add { value } | VarAction::Subtract { value } | VarAction::Multiply { value } | VarAction::Divide { value } => {
                encode(&format!("{{VNAME}} = {{VNAME}} {} {value}", self.op_name()), &me())
            }
        }
    }
}

// ---- `#!` line templates ---------------------------------------------------------------------

fn vname(v: &VarRef) -> String {
    format!("VNAME:{},{}", v.device, v.id)
}

/// The `#!` template a stored line's text uses: `#!"text with {KEY}";KEY="VNAME:d,v";…`.
fn encode(text: &str, vars: &[(&str, String)]) -> String {
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = format!("#!\"{}\"", q(text));
    for (k, v) in vars {
        out.push_str(&format!(";{k}=\"{}\"", q(v)));
    }
    out
}

/// A quoted string from `s` (just past its opening quote): the text and what follows it.
fn read_quoted(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            }
            '"' => return Some((out, &s[i + 1..])),
            c => out.push(c),
        }
    }
    None
}

/// The device command a line sends and its static parameters (what `AddCode` takes), or `None`
/// for a line that isn't a plain device command. Lives here, not on `CodeItem`, so the model
/// stays free of `ops` (it returns an [`ops`](crate::ops)-owned [`CodeParam`]).
pub fn code_command(ci: &CodeItem) -> Option<(String, Vec<CodeParam>)> {
    let doc = roxmltree::Document::parse(&ci.cmdcond).ok()?;
    let cmd = doc.descendants().find(|n| n.has_tag_name("devicecommand"))?;
    let name = crate::xml::child_text(cmd, "command")?.to_string();
    let params = cmd
        .descendants()
        .filter(|n| n.has_tag_name("param"))
        .map(|n| {
            let value = crate::xml::child(n, "value");
            CodeParam {
                name: crate::xml::child_text(n, "name").unwrap_or_default().to_string(),
                r#type: value.and_then(|v| v.attribute("type")).unwrap_or("STRING").to_string(),
                value: value.and_then(|v| crate::xml::child_text(v, "static")).unwrap_or_default().to_string(),
            }
        })
        .collect();
    Some((name, params))
}

/// A code line as Composer shows it: NAME replaced by the device it acts on, `#!` templates
/// expanded, an If's AND/OR parts after its own test ("If A is on AND B is off"). Lives here,
/// not on `CodeItem`, so the model stays free of the render engine.
pub fn code_text(ci: &CodeItem, p: &Project) -> String {
    let mut t = render(&ci.display, ci.device, p);
    for part in &ci.expression {
        t.push(' ');
        t.push_str(&render(&part.display, part.device, p));
    }
    t
}

/// A stored line as people read it: Composer's `#!` templates expanded (variable, device and
/// room references named) and NAME replaced by the line's device.
pub fn render(display: &str, device: u32, p: &Project) -> String {
    let Some(rest) = display.strip_prefix("#!\"") else {
        return if display.contains("NAME") { replace_word(display, "NAME", &p.name_of(device)) } else { display.to_string() };
    };
    let Some((text, mut rest)) = read_quoted(rest) else { return display.to_string() };
    let mut vars = std::collections::HashMap::new();
    while let Some(r) = rest.strip_prefix(';') {
        let Some((key, r)) = r.split_once("=\"") else { break };
        let Some((val, r)) = read_quoted(r) else { break };
        vars.insert(key.to_string(), val);
        rest = r;
    }
    let mut out = String::new();
    let mut s = text.as_str();
    while let Some(i) = s.find('{') {
        out.push_str(&s[..i]);
        match s[i..].find('}') {
            Some(j) => {
                let key = &s[i + 1..i + j];
                match vars.get(key) {
                    Some(v) => out.push_str(&reference(v, p)),
                    None => out.push_str(&s[i..=i + j]),
                }
                s = &s[i + j + 1..];
            }
            None => {
                out.push_str(&s[i..]);
                s = "";
            }
        }
    }
    out.push_str(s);
    if out.contains("NAME") { replace_word(&out, "NAME", &p.name_of(device)) } else { out }
}

/// The devices whose variables a stored line names (`VNAME:dev,var` in its `#!` template), so
/// a view can read their live variables to name them.
pub fn variable_devices_in(lines: &[CodeItem]) -> Vec<u32> {
    let mut out = Vec::new();
    for line in lines {
        for (i, _) in line.display.match_indices("VNAME:").chain(line.display.match_indices("VAR:")) {
            let rest = &line.display[i..];
            let digits: String = rest.split(':').nth(1).unwrap_or("").chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(d) = digits.parse::<u32>() {
                out.push(d);
            }
        }
        out.extend(variable_devices_in(&line.expression));
        out.extend(variable_devices_in(&line.children));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// `VNAME:dev,var`, `DEV:id,…`, `RNAME:id` in a `#!` template, named.
fn reference(v: &str, p: &Project) -> String {
    let ids = |s: &str| s.split(',').filter_map(|x| x.trim().parse::<u32>().ok()).collect::<Vec<_>>();
    if let Some(r) = v.strip_prefix("VNAME:").or_else(|| v.strip_prefix("VAR:")) {
        if let [d, id, ..] = ids(r)[..] {
            return variable_name(p, d, id);
        }
    } else if let Some(r) = v.strip_prefix("DEV:") {
        return ids(r).into_iter().map(|d| p.name_of(d)).collect::<Vec<_>>().join(", ");
    } else if let Some(r) = v.strip_prefix("RNAME:") {
        if let Some(d) = ids(r).first() {
            return p.name_of(*d);
        }
    }
    v.to_string()
}

/// A variable as a line names it: the project's own by name, a device's as "Device->NAME".
pub fn variable_name(p: &Project, device: u32, id: u32) -> String {
    let name = p.variables.iter().find(|v| v.device == device && v.id == id).map(|v| v.name.clone()).unwrap_or_else(|| format!("variable {id}"));
    if device == VARIABLES_AGENT || p.item(device).is_none() { name } else { format!("{}->{name}", p.name_of(device)) }
}

/// What a line is, for people and the UI: `command`, `if`, `while`, `else`, `comment`,
/// `delay`, `stop`, `break`, `variable` or `operator`.
pub fn role(c: &CodeItem) -> &'static str {
    match c.kind {
        kind::CONDITIONAL => "if",
        kind::LOOP => "while",
        kind::ELSE => "else",
        kind::COMMENT => "comment",
        kind::OPERATOR => "operator",
        _ if c.cmdcond.contains(r#"owneridtype="variable""#) => "variable",
        _ if c.cmdcond.contains("<command>DELAY</command>") => "delay",
        _ if c.cmdcond.contains("<command>RETURN</command>") => "stop",
        _ if c.cmdcond.contains("<command>BREAK</command>") => "break",
        _ => "command",
    }
}

/// Lines can be nested only under these (Composer's tree takes drops nowhere else).
pub fn is_block(kind: u32) -> bool {
    matches!(kind, kind::CONDITIONAL | kind::LOOP | kind::ELSE)
}

// ---- completing and checking ops -------------------------------------------------------------

/// Fill in what an op leaves to the project and its drivers (a line's text, a variable's
/// type) and check it against them: the conditional exists and takes these values, the
/// variable exists and can be set. Runs before an op is predicted or sent.
pub fn complete(op: &mut Op, p: &Project, cat: &Catalog) -> Result<(), String> {
    match op {
        Op::AddConditional { r#loop, condition, display, .. } => {
            complete_condition(condition, display, if *r#loop { "While" } else { "If" }, p, cat)?;
        }
        Op::EditCode { device, event, id, line } => {
            let part = p.programming.get(&crate::model::event_key(*device, *event)).is_some_and(|c| find_part(c, *id).is_some());
            match line {
                LineSpec::AddConditional { r#loop: true, .. } if part => return Err("an AND/OR part is a test, not a While".into()),
                // A part's test is stored without If in front.
                LineSpec::AddConditional { condition, display, .. } if part => complete_condition(condition, display, "", p, cat)?,
                _ => {
                    if let Some(mut op) = line.to_op(*device, *event) {
                        complete(&mut op, p, cat)?;
                        *line = LineSpec::from_op(op).expect("an add op stays one");
                    }
                }
            }
        }
        Op::AddConditionPart { condition, display, .. } => complete_condition(condition, display, "", p, cat)?,
        Op::AddVariableCommand { variable, action, display, var_type: t, .. } => {
            let v = find_var(p, variable)?;
            if v.readonly {
                return Err(format!("“{}” is read-only; its driver sets it", v.name));
            }
            *t = v.var_type;
            if !var_type::programmable(v.var_type) {
                return Err(format!("{} variables can't be set here yet", var_type::label(v.var_type)));
            }
            let numeric = matches!(v.var_type, var_type::NUMBER | var_type::FLOAT);
            match action {
                VarAction::Toggle if v.var_type != var_type::BOOLEAN => return Err(format!("only a Boolean can be toggled; “{}” is a {}", v.name, var_type::label(v.var_type))),
                VarAction::Add { .. } | VarAction::Subtract { .. } | VarAction::Multiply { .. } | VarAction::Divide { .. } | VarAction::Random { .. } if !numeric => {
                    return Err(format!("arithmetic needs a Number or Float; “{}” is a {}", v.name, var_type::label(v.var_type)));
                }
                VarAction::Set { value } | VarAction::Add { value } | VarAction::Subtract { value } | VarAction::Multiply { value } | VarAction::Divide { value } => {
                    *value = variable_value(v.var_type, value)?;
                }
                VarAction::Random { min, max } => {
                    *min = variable_value(v.var_type, min)?;
                    *max = variable_value(v.var_type, max)?;
                }
                VarAction::Copy { from } => {
                    find_var(p, from)?;
                }
                VarAction::Toggle => {}
            }
            if display.trim().is_empty() {
                *display = action.display(variable, v.var_type);
            }
        }
        Op::AddControl { control, .. } => match control {
            Control::Delay { ms: 0 } => return Err("a delay needs a length (ms)".into()),
            Control::Comment { text } if text.trim().is_empty() => return Err("a comment needs some text".into()),
            _ => {}
        },
        _ => {}
    }
    Ok(())
}

/// Check a test against the device's conditional or the variable, and write its line's text
/// (`word` first: If or While) when `display` is empty.
fn complete_condition(condition: &mut Condition, display: &mut String, word: &str, p: &Project, cat: &Catalog) -> Result<(), String> {
    match condition {
        Condition::Device { target, name, logic, params } => {
            let who = p.name_of(*target);
            let info = cat.devices.get(target).ok_or_else(|| format!("“{who}” has no driver definition to take conditionals from"))?;
            let builtin = builtin_conditionals(info);
            let def = info.conditionals.iter().chain(&builtin).find(|c| c.name == *name).ok_or_else(|| {
                let have: Vec<&str> =
                    info.conditionals.iter().chain(&builtin).filter(|c| !c.name.is_empty()).map(|c| c.name.as_str()).collect();
                if have.is_empty() {
                    format!("“{who}” has no conditionals")
                } else {
                    format!("“{who}” has no conditional “{name}”; its conditionals are: {}", have.join(", "))
                }
            })?;
            let s = shape(def);
            if let Some(why) = s.unsupported {
                return Err(why);
            }
            match (s.logic.is_empty(), *logic) {
                (true, Some(_)) => return Err(format!("“{name}” takes no comparison; leave logic out")),
                (false, None) => *logic = Some(Logic::Equal),
                (false, Some(l)) if !s.logic.contains(&l) => {
                    return Err(format!("“{name}” can only compare with: {}", s.logic.iter().map(|l| l.driver()).collect::<Vec<_>>().join(", ")));
                }
                _ => {}
            }
            let mut out = Vec::new();
            for want in &s.params {
                let given = params.iter().find(|x| x.name.eq_ignore_ascii_case(&want.name)).ok_or_else(|| {
                    format!("“{name}” needs a value for {}{}", want.name, if want.items.is_empty() { String::new() } else { format!(" (one of: {})", want.items.join(", ")) })
                })?;
                check_value(name, want, &given.value)?;
                // Composer sends every conditional value as a STRING static.
                out.push(CodeParam { name: want.name.clone(), r#type: "STRING".into(), value: given.value.clone() });
            }
            if let Some(extra) = params.iter().find(|x| !s.params.iter().any(|w| w.name.eq_ignore_ascii_case(&x.name))) {
                return Err(format!("“{name}” has no parameter {}", extra.name));
            }
            *params = out;
            if display.trim().is_empty() {
                *display = condition_display(condition, word, Some(def));
            }
        }
        Condition::Variable { variable, logic, value, other, var_type: t } => {
            let v = find_var(p, variable)?;
            *t = v.var_type;
            let allowed: &[Logic] = match v.var_type {
                var_type::NUMBER | var_type::FLOAT => &Logic::ALL,
                var_type::STRING | var_type::BOOLEAN => &Logic::EQUALITY,
                other => return Err(format!("{} variables can't be tested here yet", var_type::label(other))),
            };
            if !allowed.contains(logic) {
                return Err(format!("a {} variable can only be compared with: equal, not_equal", var_type::label(v.var_type)));
            }
            match (other, value.as_mut()) {
                (Some(o), _) => {
                    find_var(p, o)?;
                    *value = None;
                }
                (None, Some(val)) => {
                    *val = variable_value(v.var_type, val)?;
                    if v.var_type == var_type::BOOLEAN && *logic == Logic::NotEqual {
                        // Composer offers "is True" / "is False" only.
                        *val = if val == "1" { "0".into() } else { "1".into() };
                        *logic = Logic::Equal;
                    }
                }
                (None, None) => return Err(format!("say what to compare “{}” with: a value, or another variable", v.name)),
            }
            if display.trim().is_empty() {
                *display = condition_display(condition, word, None);
            }
        }
    }
    Ok(())
}

/// The text of a new If/While line (what [`complete`] fills in, and predictions fall back to).
pub fn condition_display(c: &Condition, word: &str, def: Option<&ConditionalDef>) -> String {
    c.display(word, def)
}

/// The devices whose variables a change tests or sets, so their live variables can be read
/// before it is checked (a driver's own variables aren't in the project file).
pub fn variable_devices(op: &Op) -> Vec<u32> {
    match op {
        Op::EditCode { device, event, line, .. } => line.to_op(*device, *event).map(|op| variable_devices(&op)).unwrap_or_default(),
        Op::AddConditional { condition: Condition::Variable { variable, other, .. }, .. }
        | Op::AddConditionPart { condition: Condition::Variable { variable, other, .. }, .. } => {
            std::iter::once(variable.device).chain(other.iter().map(|o| o.device)).collect()
        }
        Op::AddVariableCommand { variable, action, .. } => {
            let from = match action {
                VarAction::Copy { from } => Some(from.device),
                _ => None,
            };
            std::iter::once(variable.device).chain(from).collect()
        }
        _ => vec![],
    }
}

fn find_var<'a>(p: &'a Project, r: &VarRef) -> Result<&'a crate::model::Variable, String> {
    p.variables
        .iter()
        .find(|v| v.device == r.device && v.id == r.id)
        .ok_or_else(|| format!("{} has no variable #{} (get_variables lists them)", p.name_of(r.device), r.id))
}

/// A value as Director wants it for a variable of type `t`, checked and written back in one
/// form: Booleans as 1/0, a Number as a 32-bit whole number, a Float as a finite number in
/// plain decimal ("+.5" → "0.5", "1e3" → "1000"). Composer reads a Number's value as a 32-bit
/// integer and its Variables view fails on anything else, so a value that wouldn't fit is
/// refused here, whether it is a new variable's or one a line sets or tests. Other types'
/// values pass as given, trimmed.
pub fn variable_value(t: u32, v: &str) -> Result<String, String> {
    let v = v.trim();
    match t {
        var_type::BOOLEAN => match v.to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => Ok("1".into()),
            "0" | "false" | "off" | "no" => Ok("0".into()),
            _ => Err(format!("a Boolean value is true or false (1 or 0), not “{v}”")),
        },
        var_type::NUMBER => v
            .parse::<i32>()
            .map(|n| n.to_string())
            .map_err(|_| format!("a Number value is a whole number from {} to {}, not “{v}”", i32::MIN, i32::MAX)),
        var_type::FLOAT => v
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| f.to_string())
            .ok_or_else(|| format!("a Float value is a number, not “{v}”")),
        _ => Ok(v.to_string()),
    }
}

fn check_value(cond: &str, want: &PropertyDef, v: &str) -> Result<(), String> {
    if !want.items.is_empty() && !want.items.iter().any(|i| i == v) {
        return Err(format!("“{cond}” {} must be one of: {}", want.name, want.items.join(", ")));
    }
    if matches!(want.prop_type.as_str(), "INTEGER" | "ROOM" | "DEVICE") {
        let n: f64 = v.trim().parse().map_err(|_| format!("“{cond}” {} needs a number", want.name))?;
        let bound = |b: &Option<String>| b.as_deref().and_then(|x| x.parse::<f64>().ok());
        if bound(&want.minimum).is_some_and(|m| n < m) || bound(&want.maximum).is_some_and(|m| n > m) {
            return Err(format!(
                "“{cond}” {} must be between {} and {}",
                want.name,
                want.minimum.clone().unwrap_or_default(),
                want.maximum.clone().unwrap_or_default()
            ));
        }
    }
    Ok(())
}

// ---- where lines may go ----------------------------------------------------------------------

/// The lines under `parent` (0 = the event's top level), checked to be a block.
pub(crate) fn siblings_mut(code: &mut Vec<CodeItem>, parent: u32) -> Result<&mut Vec<CodeItem>, String> {
    if parent == 0 {
        return Ok(code);
    }
    let it = find_mut(code, parent).ok_or_else(|| format!("no programming line #{parent} under that event"))?;
    if !is_block(it.kind) {
        return Err(format!("lines can only go inside an If, While or Else; #{parent} “{}” is none of those", it.display));
    }
    Ok(&mut it.children)
}

pub(crate) fn find_mut(code: &mut [CodeItem], id: u32) -> Option<&mut CodeItem> {
    for c in code.iter_mut() {
        if c.id == id {
            return Some(c);
        }
        if let Some(f) = find_mut(&mut c.children, id) {
            return Some(f);
        }
    }
    None
}

/// The line with this id, at any depth.
pub fn find<'a>(code: &'a [CodeItem], id: u32) -> Option<&'a CodeItem> {
    for c in code {
        if c.id == id {
            return Some(c);
        }
        if let Some(f) = find(&c.children, id) {
            return Some(f);
        }
    }
    None
}

/// Where `line` goes among `siblings` (before `before`, 0 = the end), or why it can't: nothing
/// goes between an If and its Else, and an Else goes only right after an If that has none.
pub(crate) fn position(siblings: &[CodeItem], before: u32, line_kind: u32) -> Result<usize, String> {
    let pos = if before == 0 {
        siblings.len()
    } else {
        siblings.iter().position(|c| c.id == before).ok_or_else(|| format!("line #{before} isn't at that level of the script"))?
    };
    if siblings.get(pos).is_some_and(|c| c.kind == kind::ELSE) {
        return Err("nothing can go between an If and its Else".into());
    }
    if line_kind == kind::ELSE && !pos.checked_sub(1).and_then(|i| siblings.get(i)).is_some_and(|c| c.kind == kind::CONDITIONAL) {
        return Err("an Else goes right after an If (one without an Else already)".into());
    }
    Ok(pos)
}

/// Take line `id` out of the script, with the Else that belongs to it when it's an If
/// (Director moves and removes them together). Returns them, If first.
pub(crate) fn detach(code: &mut Vec<CodeItem>, id: u32) -> Option<Vec<CodeItem>> {
    if let Some(pos) = code.iter().position(|c| c.id == id) {
        let mut out = vec![code.remove(pos)];
        if out[0].kind == kind::CONDITIONAL && code.get(pos).is_some_and(|c| c.kind == kind::ELSE) {
            out.push(code.remove(pos));
        }
        return Some(out);
    }
    code.iter_mut().find_map(|c| detach(&mut c.children, id))
}

/// Every id in these lines and under them, AND/OR parts included, in the order Director
/// numbers them as they are added one by one: a line, its parts, then what's inside it.
pub(crate) fn ids(code: &[CodeItem], out: &mut Vec<u32>) {
    for c in code {
        out.push(c.id);
        ids(&c.expression, out);
        ids(&c.children, out);
    }
}

// ---- reading lines back, copying them --------------------------------------------------------

impl Logic {
    fn from_driver(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.driver() == s)
    }
    fn from_symbol(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.symbol() == s)
    }
}

/// What a stored If or While (or a compound part) tests, read back from its `cmdcond`: the
/// inverse of [`Condition::xml`], so a line can be edited with its current values. `None` for
/// a test this module doesn't write.
pub fn parse_condition(ci: &CodeItem) -> Option<Condition> {
    let doc = roxmltree::Document::parse(&ci.cmdcond).ok()?;
    let c = doc.descendants().find(|n| n.has_tag_name("deviceconditional"))?;
    fn named<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
        n.children().find(|p| p.has_tag_name("param") && p.attribute("name") == Some(name))
    }
    let num = |name: &str| -> Option<u32> { named(c, name)?.text()?.trim().parse().ok() };
    if c.attribute("owneridtype") == Some("variable") {
        let variable = VarRef { device: ci.device, id: c.attribute("owneriditem")?.parse().ok()? };
        let logic = Logic::from_symbol(c.attribute("name")?)?;
        let other = num("deviceid").zip(num("variableid")).map(|(device, id)| VarRef { device, id });
        let value = match other {
            Some(_) => None,
            None => Some(named(c, "value")?.text().unwrap_or_default().to_string()),
        };
        return Some(Condition::Variable { variable, logic, value, other, var_type: 0 });
    }
    let name = crate::xml::child_text(c, "name")?.to_string();
    let logic = match crate::xml::child_text(c, "conditional") {
        Some(l) => Some(Logic::from_driver(l.trim())?),
        None => None,
    };
    let params = c
        .descendants()
        .filter(|n| n.has_tag_name("param"))
        .map(|n| {
            let value = crate::xml::child(n, "value");
            CodeParam {
                name: crate::xml::child_text(n, "name").unwrap_or_default().to_string(),
                r#type: value.and_then(|v| v.attribute("type")).unwrap_or("STRING").to_string(),
                value: value.and_then(|v| crate::xml::child_text(v, "static")).unwrap_or_default().to_string(),
            }
        })
        .collect();
    Some(Condition::Device { target: ci.device, name, logic, params })
}

/// A Delay or comment line's values, read back (the controls that take any).
pub fn parse_control(ci: &CodeItem) -> Option<Control> {
    match role(ci) {
        "comment" => Some(Control::Comment { text: ci.display.clone() }),
        "delay" => {
            let (_, params) = code_command(ci)?;
            Some(Control::Delay { ms: params.iter().find(|p| p.name == "time")?.value.trim().parse().ok()? })
        }
        "stop" => Some(Control::Stop),
        "break" => Some(Control::Break),
        _ => None,
    }
}

/// Copies of lines `ids` of one script, in script order, each with what's nested under it, its
/// AND/OR parts, and an If with its Else (they go together, as Director moves them). A line
/// under another one picked is already in its copy. An Else can't be picked on its own.
pub fn copy_lines(code: &[CodeItem], ids: &[u32]) -> Result<Vec<CodeItem>, String> {
    if ids.is_empty() {
        return Err("say which lines to copy".into());
    }
    for id in ids {
        if find_part(code, *id).is_some() {
            return Err(format!("#{id} is an AND/OR part of a test: copy the If it belongs to"));
        }
        let line = find(code, *id).ok_or_else(|| format!("no programming line #{id} under that event"))?;
        if line.kind == kind::ELSE {
            return Err(format!("line #{id} is an Else: copy its If, which brings the Else along"));
        }
    }
    fn walk(lines: &[CodeItem], ids: &[u32], out: &mut Vec<CodeItem>) {
        let mut i = 0;
        while i < lines.len() {
            let l = &lines[i];
            if ids.contains(&l.id) {
                out.push(l.clone());
                if l.kind == kind::CONDITIONAL && lines.get(i + 1).is_some_and(|n| n.kind == kind::ELSE) {
                    out.push(lines[i + 1].clone());
                    i += 1;
                }
            } else {
                walk(&l.children, ids, out);
            }
            i += 1;
        }
    }
    let mut out = Vec::new();
    walk(code, ids, &mut out);
    Ok(out)
}

/// Give these lines (with their parts and what's under them) fresh ids from `next` on, in the
/// order Director numbers them as they are added one by one (see [`ids`]).
pub fn renumber(lines: &mut [CodeItem], next: &mut u32) {
    for l in lines {
        l.id = *next;
        *next += 1;
        renumber(&mut l.expression, next);
        renumber(&mut l.children, next);
    }
}

/// The devices these lines (their parts and what's under them) are filed under.
pub fn devices_in(lines: &[CodeItem], out: &mut Vec<u32>) {
    for l in lines {
        if !out.contains(&l.device) {
            out.push(l.device);
        }
        devices_in(&l.expression, out);
        devices_in(&l.children, out);
    }
}

/// Fill in what a copy needs from the project as earlier changes leave it (the lines, read
/// from their event, numbered as Director is predicted to number them where they go), and
/// what removing an AND/OR part takes with it.
pub fn prepare(op: &mut Op, p: &Project) {
    // The AND/OR parts of a line being removed and of what goes with it, removed first.
    if let Op::RemoveCode { device, event, id, parts } = op {
        let code = p.programming.get(&crate::model::event_key(*device, *event)).map(Vec::as_slice).unwrap_or_default();
        *parts = removed_parts(code, *id);
    }
    // The parts that go with the one removed, as they are now.
    if let Op::RemoveConditionPart { device, event, id, ids } = op {
        let code = p.programming.get(&crate::model::event_key(*device, *event));
        *ids = code.and_then(|c| find_part(c, *id)).map(|(owner, at)| part_pair(&owner.expression, at)).unwrap_or_default();
    }
    if let Op::CopyCode { device, event, from_device, from_event, ids: picked, lines, .. } = op {
        if lines.is_empty() {
            let from = p.programming.get(&crate::model::event_key(*from_device, *from_event)).map(Vec::as_slice).unwrap_or_default();
            *lines = copy_lines(from, picked).unwrap_or_default();
        }
        let mut next = p.programming.get(&crate::model::event_key(*device, *event)).map(|c| max_id(c)).unwrap_or(0) + 1;
        renumber(lines, &mut next);
    }
}

// ---- changing lines in place, AND/OR parts ----------------------------------------------------

/// Change line or AND/OR part `id` in place, as `UpdateCodeItemCommand` does: its device, text
/// and command or test change; its id, what's inside it, its parts and whether it's enabled
/// don't. Director's call takes no kind, so a line keeps its own: an If stays an If, a command
/// a command, an AND/OR part a part.
pub fn edit(code: &mut [CodeItem], id: u32, spec: &LineSpec) -> Result<(), String> {
    let (k, device, display, cmdcond) = spec.parts();
    let part = find_part(code, id).is_some();
    // A part's test is stored without If in front.
    let display = match spec {
        LineSpec::AddConditional { condition, display: given, .. } if part && given.trim().is_empty() => condition.display("", None),
        _ => display,
    };
    let it = if part {
        let (owner, at) = find_part_mut(code, id).expect("found above");
        &mut owner.expression[at]
    } else {
        find_mut(code, id).ok_or_else(|| format!("no programming line #{id} under that event"))?
    };
    let block = |k: u32| matches!(k, kind::CONDITIONAL | kind::LOOP);
    let refused = match (part, it.kind) {
        (_, kind::ELSE) => Some("an Else has nothing to change; change its If"),
        (true, kind::OPERATOR) => (k != kind::OPERATOR).then_some("that's an AND or OR: change it with {op: operator, operator: and | or}"),
        (true, _) => (k != kind::CONDITIONAL || matches!(spec, LineSpec::AddConditional { r#loop: true, .. }))
            .then_some("that's a test in an If's AND/OR parts: change it to another test ({op: add_conditional, condition})"),
        (false, _) if k == kind::OPERATOR => Some("only an AND/OR part of a test can become AND or OR"),
        (false, old) if old != k && block(old) && block(k) => Some("an If stays an If and a While a While when changed in place; remove it and add the other"),
        (false, old) if old != k => {
            Some("a line keeps its kind when changed in place (a command stays a command, a comment a comment, an If an If); remove it and add the new one")
        }
        _ => None,
    };
    if let Some(why) = refused {
        return Err(why.into());
    }
    it.device = device;
    it.display = display;
    it.cmdcond = cmdcond;
    Ok(())
}

/// The If or While whose AND/OR part `id` is, and where the part sits in its test.
pub fn find_part(code: &[CodeItem], id: u32) -> Option<(&CodeItem, usize)> {
    for c in code {
        if let Some(at) = c.expression.iter().position(|x| x.id == id) {
            return Some((c, at));
        }
        if let Some(f) = find_part(&c.children, id) {
            return Some(f);
        }
    }
    None
}

fn find_part_mut(code: &mut [CodeItem], id: u32) -> Option<(&mut CodeItem, usize)> {
    for c in code.iter_mut() {
        if let Some(at) = c.expression.iter().position(|x| x.id == id) {
            return Some((c, at));
        }
        if let Some(f) = find_part_mut(&mut c.children, id) {
            return Some(f);
        }
    }
    None
}

/// That an If's AND/OR parts go AND or OR, then a test, and so on, ending in a test. Director
/// stores them in any order (two in a row were taken on the Virtual Director), so this is
/// checked here before parts are added.
pub fn check_parts(parts: &[CodeItem]) -> Result<(), String> {
    let ok = parts.len() % 2 == 0
        && parts.iter().enumerate().all(|(i, x)| if i % 2 == 0 { x.kind == kind::OPERATOR } else { x.kind == kind::CONDITIONAL });
    if ok {
        Ok(())
    } else {
        Err("its AND/OR parts are out of order (they go AND or OR, then a test, and so on); remove the stray part first".into())
    }
}

/// What removing part `at` of a test takes, so the rest stays in order: a test goes with the
/// AND/OR before it, an AND/OR with the test after it. A part out of order goes on its own.
pub fn part_pair(parts: &[CodeItem], at: usize) -> Vec<u32> {
    let op = |i: usize| parts.get(i).is_some_and(|x| x.kind == kind::OPERATOR);
    let Some(x) = parts.get(at) else { return vec![] };
    if op(at) {
        match parts.get(at + 1) {
            Some(n) if !op(at + 1) => vec![x.id, n.id],
            _ => vec![x.id],
        }
    } else if at > 0 && op(at - 1) {
        vec![parts[at - 1].id, x.id]
    } else {
        vec![x.id]
    }
}

/// Join `test` on to If `id`'s test with `operator`, before part `before` (an AND or OR of that
/// If; 0 = at the end). The two parts are numbered as Director is predicted to number them.
pub fn add_part(code: &mut [CodeItem], id: u32, before: u32, operator: Joiner, test: CodeItem) -> Result<(), String> {
    let next = max_id(code) + 1;
    if find_part(code, id).is_some() {
        return Err(format!("#{id} is itself an AND/OR part; give the id of the If it belongs to"));
    }
    let owner = find_mut(code, id).ok_or_else(|| format!("no programming line #{id} under that event"))?;
    match owner.kind {
        kind::CONDITIONAL => {}
        // Seen on the Virtual Director: removing a While with parts leaves its first part
        // behind as a line of its own.
        kind::LOOP => return Err("AND/OR parts go on an If; Director doesn't remove a While with them cleanly".into()),
        _ => return Err(format!("line #{id} “{}” isn't an If", owner.display)),
    }
    check_parts(&owner.expression)?;
    let at = if before == 0 {
        owner.expression.len()
    } else {
        owner
            .expression
            .iter()
            .position(|x| x.id == before && x.kind == kind::OPERATOR)
            .ok_or_else(|| format!("#{before} isn't an AND or OR of that If's test; new parts go before one, or at the end (0)"))?
    };
    let joiner = CodeItem {
        id: next,
        kind: kind::OPERATOR,
        device: SYSTEM_DEVICE,
        display: operator.word().into(),
        enabled: true,
        cmdcond: String::new(),
        children: vec![],
        expression: vec![],
    };
    let test = CodeItem { id: next + 1, kind: kind::CONDITIONAL, enabled: true, children: vec![], expression: vec![], ..test };
    owner.expression.splice(at..at, [joiner, test]);
    Ok(())
}

/// Take AND/OR part `id` out of its If's test, with the part that goes with it
/// ([`part_pair`]). Returns the ids taken out.
pub fn remove_part(code: &mut [CodeItem], id: u32) -> Result<Vec<u32>, String> {
    if find_part(code, id).is_none() {
        return Err(match find(code, id) {
            Some(_) => format!("line #{id} isn't an AND/OR part; remove it with remove_code"),
            None => format!("no AND/OR part #{id} under that event"),
        });
    }
    let (owner, at) = find_part_mut(code, id).expect("found above");
    let pair = part_pair(&owner.expression, at);
    owner.expression.retain(|x| !pair.contains(&x.id));
    Ok(pair)
}

/// The AND/OR parts that go when line `id` is removed: its own, those of the lines inside it,
/// and for an If those of its Else's lines, in script order.
pub fn removed_parts(code: &[CodeItem], id: u32) -> Vec<u32> {
    fn all(lines: &[CodeItem], out: &mut Vec<u32>) {
        for l in lines {
            out.extend(l.expression.iter().map(|x| x.id));
            all(&l.children, out);
        }
    }
    fn at(code: &[CodeItem], id: u32) -> Option<&[CodeItem]> {
        if let Some(i) = code.iter().position(|c| c.id == id) {
            let with_else = code[i].kind == kind::CONDITIONAL && code.get(i + 1).is_some_and(|c| c.kind == kind::ELSE);
            return Some(&code[i..if with_else { i + 2 } else { i + 1 }]);
        }
        code.iter().find_map(|c| at(&c.children, id))
    }
    let mut out = Vec::new();
    if let Some(gone) = at(code, id) {
        all(gone, &mut out);
    }
    out
}

/// The highest line or part id in a script (0 for none).
pub fn max_id(code: &[CodeItem]) -> u32 {
    code.iter().map(|c| c.id.max(max_id(&c.expression)).max(max_id(&c.children))).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(name: &str, kind: &str, description: &str) -> ConditionalDef {
        ConditionalDef { name: name.into(), kind: kind.into(), description: description.into(), ..Default::default() }
    }

    fn line(cmdcond: &str) -> CodeItem {
        CodeItem { id: 1, kind: 1, device: 20, display: String::new(), enabled: true, cmdcond: cmdcond.into(), children: vec![], expression: vec![] }
    }

    #[test]
    fn lines_name_the_devices_whose_variables_they_use() {
        // As Director stored an If on a driver's own variable on a Control4 controller.
        let mut outer = line("");
        outer.display = r#"#!"If {VNAME} GREATER THAN 10";VNAME="VNAME:255,1003""#.into();
        let mut inner = line("");
        inner.display = r#"#!"Set {VNAME} to the value of {SRC_VNAME}";VNAME="VNAME:100001,1125";SRC_VNAME="VNAME:381,1007""#.into();
        outer.children.push(inner);
        assert_eq!(variable_devices_in(&[outer, line("")]), [255, 381, 100001]);
    }

    #[test]
    fn code_command_reads_name_and_params() {
        let ci = line(r#"<devicecommand><command>SET_LEVEL</command><params><param><name>LEVEL</name><value type="INTEGER"><static>75</static></value></param></params></devicecommand>"#);
        let (cmd, params) = code_command(&ci).unwrap();
        assert_eq!(cmd, "SET_LEVEL");
        assert_eq!(params.len(), 1);
        assert_eq!((params[0].name.as_str(), params[0].r#type.as_str(), params[0].value.as_str()), ("LEVEL", "INTEGER", "75"));
        // A line that isn't a plain device command has no command.
        assert!(code_command(&line("<condition/>")).is_none());
    }

    #[test]
    fn device_conditional_xml_and_text() {
        let c = Condition::Device { target: 1239, name: "LOAD_ON".into(), logic: None, params: vec![] };
        assert_eq!(c.xml(), r#"<deviceconditional owneridtype="" owneriditem="-1"><name>LOAD_ON</name></deviceconditional>"#);
        assert_eq!(c.display("If", Some(&def("LOAD_ON", "", "NAME is on"))), "If NAME is on");
        let n = Condition::Device {
            target: 5,
            name: "NUMBER_LIGHT_LEVEL".into(),
            logic: Some(Logic::GreaterThan),
            params: vec![CodeParam { name: "VALUE".into(), r#type: "STRING".into(), value: "50".into() }],
        };
        assert_eq!(
            n.xml(),
            r#"<deviceconditional owneridtype="" owneriditem="-1"><name>NUMBER_LIGHT_LEVEL</name><conditional>GREATER_THAN</conditional><params><param><name>VALUE</name><value type="STRING"><static>50</static></value></param></params></deviceconditional>"#
        );
        assert_eq!(n.display("While", Some(&def("NUMBER_LIGHT_LEVEL", "NUMBER", "NAME is LOGIC INTEGER"))), "While NAME is Greater Than 50");
    }

    #[test]
    fn shapes_follow_the_declared_type() {
        assert!(shape(&def("LOAD_ON", "", "NAME is on")).unsupported.is_none());
        assert!(shape(&def("IS_BRIGHTNESS_CURRENT", "", "NAME current brightness LOGIC VALUE TYPE")).unsupported.is_some());
        assert!(shape(&def("", "", "the NAME is on")).unsupported.is_some(), "id-only proxy conditionals");
        let mut b = def("BOOL_LIGHT", "BOOL", "NAME Light is STRING");
        b.true_text = Some("On".into());
        b.false_text = Some("Off".into());
        assert_eq!(shape(&b).params[0].items, ["On", "Off"]);
        assert_eq!(shape(&def("N", "NUMBER", "NAME is LOGIC INTEGER")).logic.len(), 6);
    }

    #[test]
    fn variable_lines_match_composer() {
        let v = VarRef { device: 100001, id: 1125 };
        let c = Condition::Variable { variable: v, logic: Logic::Equal, value: Some("1".into()), other: None, var_type: var_type::BOOLEAN };
        assert_eq!(c.xml(), r#"<deviceconditional owneridtype="variable" owneriditem="1125" name="=="><param name="value" type="int">1</param></deviceconditional>"#);
        assert_eq!(c.display("If", None), r#"#!"If {VNAME} is True";VNAME="VNAME:100001,1125""#);
        assert_eq!(VarAction::Toggle.xml(&v, var_type::BOOLEAN), r#"<devicecommand owneridtype="variable" owneriditem="1125" name="toggle"></devicecommand>"#);
        assert_eq!(VarAction::Add { value: "5".into() }.display(&v, var_type::NUMBER), r#"#!"{VNAME} = {VNAME} + 5";VNAME="VNAME:100001,1125""#);
    }

    #[test]
    fn stored_tests_read_back_as_written() {
        let dev = Condition::Device {
            target: 5,
            name: "NUMBER_LIGHT_LEVEL".into(),
            logic: Some(Logic::GreaterThan),
            params: vec![CodeParam { name: "VALUE".into(), r#type: "STRING".into(), value: "50".into() }],
        };
        let simple = Condition::Device { target: 5, name: "LOAD_ON".into(), logic: None, params: vec![] };
        let v = VarRef { device: 100001, id: 1125 };
        let val = Condition::Variable { variable: v, logic: Logic::LessThan, value: Some("7".into()), other: None, var_type: 0 };
        let other = Condition::Variable { variable: v, logic: Logic::NotEqual, value: None, other: Some(VarRef { device: 381, id: 1007 }), var_type: 0 };
        for c in [dev, simple, val, other] {
            let mut l = line(&c.xml());
            l.kind = kind::CONDITIONAL;
            l.device = c.device();
            assert_eq!(parse_condition(&l), Some(c));
        }
        assert_eq!(parse_condition(&line("<devicecommand><command>ON</command></devicecommand>")), None);
        let (_, _, delay) = Control::Delay { ms: 1500 }.parts();
        assert_eq!(parse_control(&line(&delay)), Some(Control::Delay { ms: 1500 }));
    }

    #[test]
    fn copies_bring_their_insides_and_else() {
        let l = |id, kind, children| CodeItem { id, kind, device: 20, display: format!("#{id}"), enabled: true, cmdcond: String::new(), children, expression: vec![] };
        let code = vec![
            l(1, kind::COMMAND, vec![]),
            l(2, kind::CONDITIONAL, vec![l(3, kind::COMMAND, vec![])]),
            l(4, kind::ELSE, vec![l(5, kind::COMMAND, vec![])]),
            l(6, kind::COMMAND, vec![]),
        ];
        let got = copy_lines(&code, &[6, 2, 3]).unwrap();
        // Script order; the If brings its Else; #3 is already inside #2.
        assert_eq!(got.iter().map(|c| c.id).collect::<Vec<_>>(), [2, 4, 6]);
        assert_eq!(got[0].children[0].id, 3);
        assert!(copy_lines(&code, &[4]).is_err(), "an Else alone");
        assert!(copy_lines(&code, &[9]).is_err());
        let mut copies = got;
        let mut next = max_id(&code) + 1;
        renumber(&mut copies, &mut next);
        assert_eq!((copies[0].id, copies[0].children[0].id, copies[1].id, copies[1].children[0].id, copies[2].id), (7, 8, 9, 10, 11));
    }

    /// A test goes with the AND/OR before it, an AND/OR with the test after it; copies
    /// renumber an If, then its parts, then what's inside it.
    #[test]
    fn parts_pair_up_and_renumber() {
        let l = |id, kind| CodeItem { id, kind, device: 20, display: format!("#{id}"), enabled: true, cmdcond: String::new(), children: vec![], expression: vec![] };
        let parts = vec![l(2, kind::OPERATOR), l(3, kind::CONDITIONAL), l(4, kind::OPERATOR), l(5, kind::CONDITIONAL)];
        assert!(check_parts(&parts).is_ok());
        assert_eq!((part_pair(&parts, 0), part_pair(&parts, 1), part_pair(&parts, 3)), (vec![2, 3], vec![2, 3], vec![4, 5]));
        assert!(check_parts(&parts[1..]).is_err(), "a test first");
        assert!(check_parts(&parts[..3]).is_err(), "ending on an AND/OR");
        assert_eq!(part_pair(&parts[1..], 0), vec![3], "a stray test goes on its own");

        let mut code = vec![CodeItem { expression: parts, children: vec![l(6, kind::COMMAND)], ..l(1, kind::CONDITIONAL) }];
        let mut next = 10;
        renumber(&mut code, &mut next);
        let mut ids = vec![];
        super::ids(&code, &mut ids);
        assert_eq!(ids, [10, 11, 12, 13, 14, 15]);
        assert_eq!(max_id(&code), 15);
    }

    #[test]
    fn templates_render_with_names() {
        let mut p = Project::default();
        p.variables.push(crate::model::Variable {
            device: 100001, id: 1125, name: "Garage Timer".into(), var_type: 4, readonly: false, hidden: false,
            description: String::new(), value: "1".into(),
        });
        assert_eq!(render(r#"#!"If {VNAME} is True";VNAME="VNAME:100001,1125""#, 100001, &p), "If Garage Timer is True");
        assert_eq!(render(r#"#!"Say \"hi\" to {X}";X="nothing""#, 0, &p), r#"Say "hi" to nothing"#);
        assert_eq!(Control::Delay { ms: 5000 }.parts().1, "delay 5 seconds");
        assert_eq!(Control::Delay { ms: 1500 }.parts().1, "delay 1500 milliseconds");
        assert_eq!(replace_word("NAME BTN_NAME is pressed", "NAME", "Lamp"), "Lamp BTN_NAME is pressed");
    }
}
