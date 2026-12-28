//! Writes a copy of the student's main.rs with calls to the tracer in worlds_trace.rs.
//!
//! Every call is inserted into an existing line, so each line of the copy is the same
//! line of main.rs. The compiler's errors, `line!()`, `#[track_caller]` and a panic's
//! backtrace all name the student's own lines.
//!
//! - Before each statement: `line(N)`, so the line is sent as it starts.
//! - After each `let`, and after each assignment to a local variable: `set!`, which
//!   sends the variable's new value.
//! - After a statement that calls a method on a local variable, or passes one as `&mut`:
//!   `update!`, which sends the value if it has changed.
//! - At the start of each function and closure: a frame, which the tracer uses to tell
//!   one call from another.
//! - Each time a loop goes round: `again(N)` with the loop's own line.
//!
//! Usage: worlds_lines [--skip-lines 3,7] main.rs > traced/main.rs
//! The calls that would go on a skipped line are left out. The build skips the lines
//! that failed to compile in an earlier copy.

use std::collections::HashSet;

use proc_macro2::LineColumn;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    BinOp, Block, Expr, ExprClosure, ExprForLoop, ExprIf, ExprLoop, ExprMatch, ExprWhile, FnArg, ImplItemFn,
    ItemConst, ItemFn, ItemStatic, Pat, Signature, Stmt, TraitItemFn,
};

const TRACER: &str = "crate::__worlds_trace";

struct Insert {
    offset: usize,
    order: usize,
    text: String,
}

struct Rewriter<'a> {
    src: &'a str,
    line_starts: Vec<usize>,
    skip: HashSet<usize>,
    inserts: Vec<Insert>,
    // The names bound so far in each function being visited, innermost last.
    // Closures share their function's names.
    locals: Vec<HashSet<String>>,
    // The offset of a block's opening brace, and a line that has just been sent with
    // nothing since that can call the world. That block's first statement sends no line
    // of its own when it is on that line.
    announced: Option<(usize, usize)>,
    // The offset of an if or a match that a statement's line call has just announced.
    line_sent: Option<usize>,
}

impl Rewriter<'_> {
    fn offset(&self, at: LineColumn) -> usize {
        let start = self.line_starts[at.line - 1];
        let rest = &self.src[start..];
        start + rest.char_indices().nth(at.column).map_or(rest.len(), |(i, _)| i)
    }

    fn insert(&mut self, at: LineColumn, text: String) {
        if text.is_empty() || self.skip.contains(&at.line) {
            return;
        }
        let offset = self.offset(at);
        self.inserts.push(Insert { offset, order: self.inserts.len(), text });
    }

    // A statement's line call goes straight after the token before the statement when that
    // token is on an earlier line, so the statement's own columns stay as they were and a
    // panic or a compile error points at the same column. The call is skipped with its
    // statement's line.
    fn insert_line_call(&mut self, before: LineColumn, start: LineColumn, text: String) {
        if text.is_empty() || self.skip.contains(&start.line) {
            return;
        }
        let at = if before.line < start.line { before } else { start };
        let offset = self.offset(at);
        let text = if at == start { text } else { format!(" {}", text.trim_end()) };
        self.inserts.push(Insert { offset, order: self.inserts.len(), text });
    }

    fn bind(&mut self, names: &[String]) {
        if let Some(locals) = self.locals.last_mut() {
            locals.extend(names.iter().cloned());
        }
    }

    fn is_local(&self, name: &str) -> bool {
        self.locals.last().is_some_and(|locals| locals.contains(name))
    }

    fn sets(line: usize, names: &[String]) -> String {
        names.iter().map(|name| format!(" {TRACER}::set!({line}, \"{name}\", {name});")).collect()
    }

    fn updates(&self, line: usize, names: &[String]) -> String {
        names
            .iter()
            .filter(|name| self.is_local(name))
            .map(|name| format!(" {TRACER}::update!({line}, \"{name}\", {name});"))
            .collect()
    }

    // The start of a function's or closure's body: a frame, then the parameters, reported on the line that names them.
    fn body_start(&mut self, at: LineColumn, line: usize, params: &[String]) {
        let mut text = format!(" let __worlds_frame = {TRACER}::enter();");
        text += &Self::sets(line, params);
        self.insert(at, text);
    }

    fn function(&mut self, sig: &Signature, block: &Block, visit_body: impl FnOnce(&mut Self)) {
        // Const functions can run at compile time, where the tracer can't.
        if sig.constness.is_some() {
            return;
        }
        let mut params = vec![];
        for arg in &sig.inputs {
            if let FnArg::Typed(typed) = arg {
                bindings(&typed.pat, &mut params);
            }
        }
        self.locals.push(HashSet::new());
        self.bind(&params);
        self.body_start(block.brace_token.span.open().end(), sig.fn_token.span.start().line, &params);
        visit_body(self);
        self.locals.pop();
    }

    // Wraps an expression in a block that first sends a line: `{ again(N); expr }`.
    fn announce(&mut self, expr: &Expr, call: &str, line: usize) {
        let span = expr.span();
        if self.skip.contains(&span.start().line) || self.skip.contains(&span.end().line) {
            return;
        }
        self.insert(span.start(), format!("{{ {TRACER}::{call}({line}); "));
        self.insert(span.end(), " }".to_string());
    }
}

// The names a pattern binds. Capitalised names, such as `None`, are constants and variants.
fn bindings(pat: &Pat, out: &mut Vec<String>) {
    match pat {
        Pat::Ident(p) => {
            let name = p.ident.to_string();
            if !name.starts_with(|c: char| c.is_uppercase()) && !out.contains(&name) {
                out.push(name);
            }
            if let Some((_, sub)) = &p.subpat {
                bindings(sub, out);
            }
        }
        Pat::Tuple(t) => t.elems.iter().for_each(|p| bindings(p, out)),
        Pat::TupleStruct(t) => t.elems.iter().for_each(|p| bindings(p, out)),
        Pat::Struct(s) => s.fields.iter().for_each(|f| bindings(&f.pat, out)),
        Pat::Slice(s) => s.elems.iter().for_each(|p| bindings(p, out)),
        Pat::Reference(r) => bindings(&r.pat, out),
        Pat::Type(t) => bindings(&t.pat, out),
        Pat::Paren(p) => bindings(&p.pat, out),
        // Every case of an or-pattern binds the same names.
        Pat::Or(o) => {
            if let Some(first) = o.cases.first() {
                bindings(first, out)
            }
        }
        _ => {}
    }
}

// The variable at the root of a place: `x` for `x`, `x.field`, `x[i]`, `*x` and `x.a.b`.
fn root(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(p) if p.qself.is_none() => p.path.get_ident().map(|i| i.to_string()),
        Expr::Field(f) => root(&f.base),
        Expr::Index(i) => root(&i.expr),
        Expr::Paren(p) => root(&p.expr),
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => root(&u.expr),
        Expr::MethodCall(m) => root(&m.receiver),
        _ => None,
    }
}

// The variables an assignment sets, including each one in `(a, b) = (b, a)`.
fn assigned(expr: &Expr, out: &mut Vec<String>) {
    let left = match expr {
        Expr::Assign(a) => &*a.left,
        Expr::Binary(b) if is_compound(&b.op) => &*b.left,
        _ => return,
    };
    targets(left, out);
}

fn targets(left: &Expr, out: &mut Vec<String>) {
    match left {
        Expr::Tuple(t) => t.elems.iter().for_each(|e| targets(e, out)),
        Expr::Array(a) => a.elems.iter().for_each(|e| targets(e, out)),
        Expr::Paren(p) => targets(&p.expr, out),
        _ => {
            if let Some(name) = root(left) {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
}

fn is_compound(op: &BinOp) -> bool {
    matches!(
        op,
        BinOp::AddAssign(_)
            | BinOp::SubAssign(_)
            | BinOp::MulAssign(_)
            | BinOp::DivAssign(_)
            | BinOp::RemAssign(_)
            | BinOp::BitXorAssign(_)
            | BinOp::BitAndAssign(_)
            | BinOp::BitOrAssign(_)
            | BinOp::ShlAssign(_)
            | BinOp::ShrAssign(_)
    )
}

// The variables a call may change: its receiver (`v.push(1)`) and each `&mut x` it is given.
fn touched(expr: &Expr, out: &mut Vec<String>) {
    let args = match expr {
        Expr::MethodCall(m) => {
            if let Some(name) = root(&m.receiver) {
                out.push(name);
            }
            touched(&m.receiver, out);
            &m.args
        }
        Expr::Call(c) => &c.args,
        _ => return,
    };
    for arg in args {
        if let Expr::Reference(r) = arg {
            if r.mutability.is_some() {
                if let Some(name) = root(&r.expr) {
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Rewriter<'_> {
    // Constants and statics are worked out at compile time, where the tracer can't run.
    fn visit_item_const(&mut self, _: &'ast ItemConst) {}
    fn visit_item_static(&mut self, _: &'ast ItemStatic) {}
    fn visit_expr_const(&mut self, _: &'ast syn::ExprConst) {}

    fn visit_item_fn(&mut self, f: &'ast ItemFn) {
        self.function(&f.sig, &f.block, |this| visit::visit_item_fn(this, f));
    }

    fn visit_impl_item_fn(&mut self, f: &'ast ImplItemFn) {
        self.function(&f.sig, &f.block, |this| visit::visit_impl_item_fn(this, f));
    }

    fn visit_trait_item_fn(&mut self, f: &'ast TraitItemFn) {
        match &f.default {
            Some(block) => self.function(&f.sig, block, |this| visit::visit_trait_item_fn(this, f)),
            None => visit::visit_trait_item_fn(self, f),
        }
    }

    fn visit_expr_closure(&mut self, c: &'ast ExprClosure) {
        if let Expr::Block(body) = &*c.body {
            let mut params = vec![];
            c.inputs.iter().for_each(|p| bindings(p, &mut params));
            self.bind(&params);
            self.body_start(body.block.brace_token.span.open().end(), c.or1_token.span.start().line, &params);
        }
        visit::visit_expr_closure(self, c);
    }

    fn visit_block(&mut self, b: &'ast Block) {
        let open = self.offset(b.brace_token.span.open().start());
        let mut sent = self.announced.take().filter(|(brace, _)| *brace == open).map(|(_, line)| line);
        let mut before = b.brace_token.span.open().end();

        for stmt in &b.stmts {
            let span = stmt.span();
            let line = span.start().line;
            let line_call = if sent == Some(line) { String::new() } else { format!("{TRACER}::line({line}); ") };
            // The next statement needs no line of its own if it is on this one's line and nothing between them can call the world.
            sent = (span.end().line == line && clean_stmt(stmt)).then_some(line);
            match stmt {
                Stmt::Item(_) => sent = None,
                Stmt::Local(local) => {
                    self.insert_line_call(before, span.start(), line_call);
                    let mut names = vec![];
                    bindings(&local.pat, &mut names);
                    self.bind(&names);
                    // A variable with no value yet is sent when it is assigned. A closure's value says nothing.
                    if let Some(init) = &local.init {
                        if !matches!(*init.expr, Expr::Closure(_)) {
                            self.insert(span.end(), Self::sets(line, &names));
                        }
                        self.line_sent = Some(self.offset(init.expr.span().start()));
                    }
                }
                Stmt::Expr(expr, semi) => {
                    self.insert_line_call(before, span.start(), line_call);
                    self.line_sent = Some(self.offset(span.start()));
                    let mut names = vec![];
                    assigned(expr, &mut names);
                    let text = if names.is_empty() {
                        if semi.is_some() {
                            touched(expr, &mut names);
                        }
                        self.updates(line, &names)
                    } else {
                        self.updates(line, &names).replace("::update!(", "::set!(")
                    };
                    if !text.is_empty() {
                        // An assignment with no semicolon is the block's last expression, and gives ().
                        let text = if semi.is_some() { text } else { format!(";{text}") };
                        self.insert(span.end(), text);
                    }
                }
                Stmt::Macro(_) => self.insert_line_call(before, span.start(), line_call),
            }
            before = span.end();
            self.visit_stmt(stmt);
        }
    }

    fn visit_expr_for_loop(&mut self, f: &'ast ExprForLoop) {
        let line = f.for_token.span.start().line;
        let mut names = vec![];
        bindings(&f.pat, &mut names);
        self.bind(&names);
        let brace = f.body.brace_token.span.open();
        self.insert(brace.end(), format!(" {TRACER}::again({line});{}", Self::sets(line, &names)));
        self.visit_expr(&f.expr);
        self.announced = Some((self.offset(brace.start()), line));
        self.visit_block(&f.body);
    }

    fn visit_expr_loop(&mut self, l: &'ast ExprLoop) {
        let line = l.loop_token.span.start().line;
        let brace = l.body.brace_token.span.open();
        self.insert(brace.end(), format!(" {TRACER}::again({line});"));
        self.announced = Some((self.offset(brace.start()), line));
        self.visit_block(&l.body);
    }

    fn visit_expr_while(&mut self, w: &'ast ExprWhile) {
        // Each check of the condition is a run of the while's line.
        let line = w.while_token.span.start().line;
        let brace = w.body.brace_token.span.open();
        let mut sent = true;
        let checked = match &*w.cond {
            Expr::Let(l) => {
                self.announce(&l.expr, "again", line);
                let mut names = vec![];
                bindings(&l.pat, &mut names);
                self.bind(&names);
                self.insert(brace.end(), Self::sets(line, &names));
                &*l.expr
            }
            // A chain of lets (`while let A = b && c`) is left as it is.
            cond if contains_let(cond) => {
                sent = false;
                cond
            }
            cond => {
                self.announce(cond, "again", line);
                cond
            }
        };
        self.visit_expr(&w.cond);
        if sent && clean(checked) {
            self.announced = Some((self.offset(brace.start()), line));
        }
        self.visit_block(&w.body);
    }

    fn visit_expr_if(&mut self, i: &'ast ExprIf) {
        let start = self.offset(i.if_token.span.start());
        let sent = self.line_sent.take() == Some(start);
        self.if_chain(i, sent);
    }

    fn visit_expr_match(&mut self, m: &'ast ExprMatch) {
        let start = self.offset(m.match_token.span.start());
        let match_line = m.match_token.span.start().line;
        // While this holds, nothing that can call the world has run since the match's line was sent.
        let mut sent = self.line_sent.take() == Some(start) && clean(&m.expr);
        self.visit_expr(&m.expr);
        for arm in &m.arms {
            let mut names = vec![];
            bindings(&arm.pat, &mut names);
            self.bind(&names);
            if let Some((_, guard)) = &arm.guard {
                sent = sent && clean(guard);
                self.visit_expr(guard);
            }
            let line = arm.body.span().start().line;
            let announced = sent && line == match_line;
            match &*arm.body {
                Expr::Block(block) if block.label.is_none() && block.attrs.is_empty() => {
                    let brace = block.block.brace_token.span.open();
                    self.insert(brace.end(), Self::sets(line, &names));
                    if announced {
                        self.announced = Some((self.offset(brace.start()), line));
                    }
                }
                body => {
                    let span = body.span();
                    if !self.skip.contains(&span.start().line) && !self.skip.contains(&span.end().line) {
                        let mut changed = vec![];
                        assigned(body, &mut changed);
                        let after = if changed.is_empty() {
                            String::new()
                        } else {
                            format!(";{}", self.updates(line, &changed).replace("::update!(", "::set!("))
                        };
                        let line_call = if announced { String::new() } else { format!(" {TRACER}::line({line});") };
                        let before = format!("{line_call}{}", Self::sets(line, &names));
                        if !before.is_empty() || !after.is_empty() {
                            self.insert(span.start(), format!("{{{before} "));
                            self.insert(span.end(), format!("{after} }}"));
                        }
                    }
                }
            }
            self.visit_expr(&arm.body);
        }
    }
}

impl Rewriter<'_> {
    // An if and the else ifs after it. sent says whether the if's line has just been sent,
    // with nothing since that can call the world.
    fn if_chain(&mut self, i: &ExprIf, sent: bool) {
        let line = i.if_token.span.start().line;
        let then_brace = i.then_branch.brace_token.span.open();
        let checked = match &*i.cond {
            Expr::Let(l) => {
                let mut names = vec![];
                bindings(&l.pat, &mut names);
                self.bind(&names);
                self.insert(then_brace.end(), Self::sets(line, &names));
                Some(&*l.expr)
            }
            cond if contains_let(cond) => None,
            cond => Some(cond),
        };
        let clean_check = sent && checked.is_some_and(clean);
        self.visit_expr(&i.cond);
        if clean_check {
            self.announced = Some((self.offset(then_brace.start()), line));
        }
        self.visit_block(&i.then_branch);

        let Some((_, else_branch)) = &i.else_branch else { return };
        match &**else_branch {
            // An else if is a line of its own, which is sent when its condition is checked.
            Expr::If(inner) => {
                let inner_line = inner.if_token.span.start().line;
                let inner_sent = if clean_check && inner_line == line {
                    true
                } else {
                    match &*inner.cond {
                        Expr::Let(l) => {
                            self.announce(&l.expr, "line", inner_line);
                            true
                        }
                        cond if contains_let(cond) => false,
                        cond => {
                            self.announce(cond, "line", inner_line);
                            true
                        }
                    }
                };
                self.if_chain(inner, inner_sent);
            }
            Expr::Block(block) => {
                let brace = block.block.brace_token.span.open();
                if clean_check && brace.start().line == line {
                    self.announced = Some((self.offset(brace.start()), line));
                }
                self.visit_block(&block.block);
            }
            other => self.visit_expr(other),
        }
    }
}

// Whether running this can't call a function, and so can't call the world. Method calls
// are allowed, because a world's functions are free functions. Closures don't run where
// they are written.
struct Clean(bool);

impl<'ast> Visit<'ast> for Clean {
    fn visit_expr_call(&mut self, _: &'ast syn::ExprCall) {
        self.0 = false;
    }
    fn visit_macro(&mut self, _: &'ast syn::Macro) {
        self.0 = false;
    }
    fn visit_expr_closure(&mut self, _: &'ast ExprClosure) {}
    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

fn clean(expr: &Expr) -> bool {
    let mut check = Clean(true);
    check.visit_expr(expr);
    check.0
}

fn clean_stmt(stmt: &Stmt) -> bool {
    let mut check = Clean(true);
    check.visit_stmt(stmt);
    check.0
}

fn contains_let(expr: &Expr) -> bool {
    match expr {
        Expr::Let(_) => true,
        Expr::Binary(b) => contains_let(&b.left) || contains_let(&b.right),
        Expr::Paren(p) => contains_let(&p.expr),
        _ => false,
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut skip = HashSet::new();
    let mut path = None;
    while let Some(arg) = args.next() {
        if arg == "--skip-lines" {
            let lines = args.next().unwrap_or_default();
            skip.extend(lines.split(',').filter_map(|line| line.trim().parse::<usize>().ok()));
        } else {
            path = Some(arg);
        }
    }
    let Some(path) = path else {
        eprintln!("usage: worlds_lines [--skip-lines 3,7] main.rs");
        std::process::exit(2);
    };

    let src = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let file = match syn::parse_file(&src) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("{path}: {error}");
            std::process::exit(1);
        }
    };

    let mut line_starts = vec![0];
    line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let mut rewriter =
        Rewriter { src: &src, line_starts, skip, inserts: vec![], locals: vec![], announced: None, line_sent: None };
    rewriter.visit_file(&file);

    // Inserting from the end keeps the earlier offsets right. Of two inserts at one
    // offset, the one made first ends up first.
    let mut inserts = rewriter.inserts;
    inserts.sort_by(|a, b| b.offset.cmp(&a.offset).then(b.order.cmp(&a.order)));
    let mut out = src.clone();
    for insert in inserts {
        out.insert_str(insert.offset, &insert.text);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("#[path = \"worlds_trace.rs\"] mod __worlds_trace;\n");
    print!("{out}");
}
