//! The TSF text service: activation, keystrokes, composition.
//!
//! Rules kept here (see Microsoft's SampleIME):
//! * document text is only touched inside an edit session (`EditSession`)
//! * no `RefCell` borrow is held across a call back into TSF, which can re-enter
//!   us (OnCompositionTerminated, language bar callbacks); a failed borrow returns
//!   E_UNEXPECTED instead of panicking inside the host application

use std::cell::{Cell, RefCell, RefMut};
use std::mem::ManuallyDrop;

use windows::core::{implement, ComObject, IUnknown, Interface, Result, GUID};
use windows::Win32::Foundation::{BOOL, E_FAIL, E_INVALIDARG, E_UNEXPECTED, FALSE, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;
use windows_core::IUnknownImpl;

use super::langbar::LangBarButton;
use super::{candwin, dll, store, utf16};
use crate::keys::{bracket_edit, from_vk, is_empty_pair, BracketEdit, Controller, Key, Mods, Next, Outcome};

#[derive(Default)]
struct State {
    thread_mgr: Option<ITfThreadMgr>,
    tid: u32,
    ctl: Controller,
    composition: Option<ITfComposition>,
    langbar: Option<ComObject<LangBarButton>>,
    /// screen rectangle of the composition, for the candidate window
    caret: RECT,
    /// caret position inside the bracket pair inserted last (see `Controller::deletes_pair`)
    pair: Option<ITfRange>,
}

#[implement(ITfTextInputProcessorEx, ITfKeyEventSink, ITfCompositionSink)]
pub struct TextService {
    state: RefCell<State>,
}

/// What to draw after a key: snapshot taken while the engine is locked.
struct View {
    commit: String,
    preedit: String,
    candidates: Vec<String>,
    highlight: usize,
    page: (usize, usize),
}

impl TextService {
    pub fn new() -> Self {
        dll::add_ref();
        TextService { state: RefCell::new(State::default()) }
    }

    fn state(&self) -> Result<RefMut<'_, State>> {
        self.state.try_borrow_mut().map_err(|_| E_UNEXPECTED.into())
    }

    /// Whether English mode is on (for the language bar).
    pub fn english(&self) -> bool {
        self.state.try_borrow().map(|s| s.ctl.english).unwrap_or(false)
    }

    /// Run a key (or mode switch) through the controller and take a snapshot.
    fn run(&self, f: impl FnOnce(&mut Controller, &mut zsp_core::Engine) -> Outcome) -> Result<(Outcome, View)> {
        let mut st = self.state()?;
        let mut store = store();
        st.ctl.tone_digits = store.tone_digits;
        st.ctl.pairs = store.pairs;
        st.ctl.digit_symbols = store.engine.scheme.types_symbol('1');
        let o = f(&mut st.ctl, &mut store.engine);
        if o.learned {
            store.save_user();
        }
        let view = View {
            commit: o.commit.clone(),
            preedit: st.ctl.preedit(&store.engine),
            candidates: st.ctl.page_candidates().to_vec(),
            highlight: st.ctl.highlight(),
            page: st.ctl.page_info(),
        };
        Ok((o, view))
    }

    /// Context with the keyboard focus (for changes not caused by a key).
    fn focus_context(&self) -> Option<ITfContext> {
        let tm = self.state.try_borrow().ok()?.thread_mgr.clone()?;
        unsafe { tm.GetFocus().ok()?.GetTop().ok() }
    }

    fn notify_langbar(&self) {
        let button = self.state.try_borrow().ok().and_then(|s| s.langbar.clone());
        if let Some(b) = button {
            b.notify();
        }
    }
}

impl Drop for TextService {
    fn drop(&mut self) {
        dll::release();
    }
}

/// Apply an outcome: edit the document, then update the candidate window.
fn apply(this: &ComObject<TextService>, ctx: Option<&ITfContext>, o: &Outcome, view: View, sync: bool) -> Result<()> {
    if o.beep {
        unsafe {
            let _ = MessageBeep(MB_OK);
        }
    }
    if o.mode_changed {
        this.notify_langbar();
    }
    let had_composition = this.state()?.composition.is_some();
    let needs_edit = !view.commit.is_empty() || (o.refresh && (had_composition || !view.preedit.is_empty()));
    if let (true, Some(ctx)) = (needs_edit, ctx) {
        let tid = this.state()?.tid;
        let session: ITfEditSession = EditSession {
            svc: this.clone(),
            ctx: ctx.clone(),
            commit: view.commit,
            bracket: o.bracket,
            preedit: view.preedit.clone(),
        }
        .into();
        let flags = if sync { TF_ES_SYNC } else { TF_ES_ASYNCDONTCARE };
        unsafe { ctx.RequestEditSession(tid, &session, TF_CONTEXT_EDIT_CONTEXT_FLAGS(flags.0 | TF_ES_READWRITE.0))? }
            .ok()?;
    }
    if view.preedit.is_empty() || view.candidates.is_empty() {
        candwin::hide();
    } else {
        let caret = this.state()?.caret;
        candwin::show(&view.candidates, view.highlight, view.page, caret);
    }
    Ok(())
}

/// Whether Backspace should take back the empty bracket pair inserted just now: the
/// caret is still inside it. With `delete` the pair is deleted as well.
fn empty_pair(this: &ComObject<TextService>, ctx: Option<&ITfContext>, key: Key, m: Mods, delete: bool) -> bool {
    let (pair, tid) = match this.state() {
        Ok(st) if st.ctl.deletes_pair(key, m) => (st.pair.clone(), st.tid),
        _ => return false,
    };
    let (Some(ctx), Some(pair), true) = (ctx, pair, store().pairs) else { return false };
    let session = ComObject::new(PairSession { ctx: ctx.clone(), pair, delete, found: Cell::new(false) });
    let access = if delete { TF_ES_READWRITE } else { TF_ES_READ };
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | access.0);
    let done = unsafe { ctx.RequestEditSession(tid, &session.to_interface::<ITfEditSession>(), flags) };
    done.is_ok_and(|hr| hr.is_ok()) && session.found.get()
}

/// Switch 中 / 英 (Shift tap, language bar click).
pub fn toggle_mode(this: &ComObject<TextService>, ctx: Option<&ITfContext>, sync: bool) -> Result<()> {
    let (o, view) = this.run(|c, e| c.toggle_english(e))?;
    let ctx = ctx.cloned().or_else(|| this.focus_context());
    apply(this, ctx.as_ref(), &o, view, sync)
}

fn mods() -> Mods {
    unsafe {
        let down = |vk: u16| GetKeyState(vk as i32) < 0;
        Mods {
            shift: down(VK_SHIFT.0),
            ctrl: down(VK_CONTROL.0),
            alt: down(VK_MENU.0),
            caps: GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0,
        }
    }
}

fn key_of(wparam: WPARAM) -> Key {
    from_vk(wparam.0 as u32)
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, ptim: Option<&ITfThreadMgr>, tid: u32) -> Result<()> {
        self.ActivateEx(ptim, tid, 0)
    }

    fn Deactivate(&self) -> Result<()> {
        let this = self.to_object();
        // commit what is being typed
        let composition = this.state()?.composition.clone();
        if let Some(comp) = composition {
            let ctx = unsafe { comp.GetRange().and_then(|r| r.GetContext()) };
            if let (Ok(ctx), Ok((o, view))) = (ctx, this.run(|c, e| c.finish(e))) {
                let _ = apply(&this, Some(&ctx), &o, view, true);
            }
        }
        let (tm, tid, button) = {
            let mut st = this.state()?;
            st.ctl.reset();
            st.composition = None;
            st.pair = None;
            (st.thread_mgr.take(), st.tid, st.langbar.take())
        };
        if let Some(tm) = tm {
            unsafe {
                if let Ok(keys) = tm.cast::<ITfKeystrokeMgr>() {
                    let _ = keys.UnadviseKeyEventSink(tid);
                }
                if let (Ok(bar), Some(button)) = (tm.cast::<ITfLangBarItemMgr>(), button) {
                    let _ = bar.RemoveItem(&button.to_interface::<ITfLangBarItemButton>().cast::<ITfLangBarItem>()?);
                }
            }
        }
        candwin::destroy();
        Ok(())
    }
}

impl ITfTextInputProcessorEx_Impl for TextService_Impl {
    fn ActivateEx(&self, ptim: Option<&ITfThreadMgr>, tid: u32, _flags: u32) -> Result<()> {
        let tm = ptim.ok_or(E_INVALIDARG)?.clone();
        store().refresh();
        super::syncwin::auto_sync();
        {
            let mut st = self.state()?;
            st.thread_mgr = Some(tm.clone());
            st.tid = tid;
        }
        let sink: ITfKeyEventSink = self.to_interface();
        unsafe { tm.cast::<ITfKeystrokeMgr>()?.AdviseKeyEventSink(tid, &sink, TRUE)? };
        // 中/英 button in the taskbar (not fatal if the language bar is unavailable)
        let button = ComObject::new(LangBarButton::new(self.to_object()));
        let added = unsafe {
            tm.cast::<ITfLangBarItemMgr>()
                .and_then(|bar| bar.AddItem(&button.to_interface::<ITfLangBarItemButton>().cast::<ITfLangBarItem>()?))
                .is_ok()
        };
        if added {
            self.state()?.langbar = Some(button);
        }
        Ok(())
    }
}

impl ITfKeyEventSink_Impl for TextService_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        if !foreground.as_bool() {
            candwin::hide();
        }
        if let Ok(mut st) = self.state() {
            st.ctl.forget_pair();
        }
        Ok(())
    }

    fn OnTestKeyDown(&self, pic: Option<&ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let (key, m) = (key_of(wparam), mods());
        let wanted = self.state()?.ctl.test_key_down(key, m);
        Ok((wanted || empty_pair(&self.to_object(), pic, key, m, false)).into())
    }

    fn OnKeyDown(&self, pic: Option<&ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let key = key_of(wparam);
        let m = mods();
        if empty_pair(&self.to_object(), pic, key, m, true) {
            self.state()?.ctl.forget_pair();
            return Ok(TRUE);
        }
        let (o, view) = self.run(|c, e| c.key_down(e, key, m))?;
        apply(&self.to_object(), pic, &o, view, true)?;
        Ok(o.eaten.into())
    }

    fn OnTestKeyUp(&self, pic: Option<&ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        self.OnKeyUp(pic, wparam, LPARAM(0))
    }

    fn OnKeyUp(&self, pic: Option<&ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        let key = key_of(wparam);
        if key != Key::Shift {
            return Ok(FALSE);
        }
        let (o, view) = self.run(|c, e| c.key_up(e, key))?;
        if o.mode_changed {
            // key-up handlers may not get a synchronous edit session
            apply(&self.to_object(), pic, &o, view, false)?;
        }
        Ok(FALSE)
    }

    fn OnPreservedKey(&self, _pic: Option<&ITfContext>, _guid: *const GUID) -> Result<BOOL> {
        Ok(FALSE)
    }
}

impl ITfCompositionSink_Impl for TextService_Impl {
    fn OnCompositionTerminated(&self, _ec: u32, _composition: Option<&ITfComposition>) -> Result<()> {
        // the application ended the composition (e.g. a mouse click)
        if let Ok(mut st) = self.state.try_borrow_mut() {
            st.composition = None;
            st.ctl.reset();
        }
        candwin::hide();
        Ok(())
    }
}

#[implement(ITfEditSession)]
struct EditSession {
    svc: ComObject<TextService>,
    ctx: ITfContext,
    commit: String,
    /// `commit` ends with a bracket to pair or step over
    bracket: bool,
    preedit: String,
}

impl ITfEditSession_Impl for EditSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        let mut composition = self.svc.state()?.composition.take();
        let mut caret = None;
        let mut pair = None;
        let result = unsafe { self.edit(ec, &mut composition, &mut caret, &mut pair) };
        let mut st = self.svc.state()?;
        st.composition = composition;
        if let Some(rc) = caret {
            st.caret = rc;
        }
        if pair.is_some() {
            st.ctl.pair_inserted();
        }
        st.pair = pair;
        result
    }
}

impl EditSession {
    /// Insert the committed text, then show the preedit in a composition.
    unsafe fn edit(
        &self,
        ec: u32,
        composition: &mut Option<ITfComposition>,
        caret: &mut Option<RECT>,
        pair: &mut Option<ITfRange>,
    ) -> Result<()> {
        let ctx = &self.ctx;
        if !self.commit.is_empty() {
            let bracket = self.commit.chars().last().filter(|_| self.bracket);
            let how = bracket.map_or(BracketEdit::Plain, |b| how_to_type(ec, ctx, composition.as_ref(), b));
            let mut text = self.commit.clone();
            match how {
                BracketEdit::Plain => {}
                BracketEdit::Pair(close) => text.push(close),
                BracketEdit::StepOver => drop(text.pop()),
            }
            let range = match composition.as_ref() {
                Some(c) => {
                    let r = c.GetRange()?;
                    r.SetText(ec, 0, &utf16(&text))?;
                    r
                }
                None if text.is_empty() => selection(ec, ctx)?,
                None => insert_at_selection(ec, ctx, &text)?,
            };
            move_caret_to_end(ec, ctx, &range)?;
            if let Some(c) = composition.take() {
                c.EndComposition(ec)?;
            }
            match how {
                BracketEdit::Plain => {}
                BracketEdit::Pair(_) => match move_caret(ec, ctx, &range, -1) {
                    Ok(at) => *pair = Some(at),
                    Err(_) => {
                        // the caret cannot go inside: leave only the opening bracket
                        shifted_end(ec, &range, -1)?.SetText(ec, 0, &[])?;
                        move_caret_to_end(ec, ctx, &range)?;
                    }
                },
                BracketEdit::StepOver => {
                    if let (Err(_), Some(b)) = (move_caret(ec, ctx, &range, 1), bracket) {
                        let range = insert_at_selection(ec, ctx, &b.to_string())?;
                        move_caret_to_end(ec, ctx, &range)?;
                    }
                }
            }
        }
        if self.preedit.is_empty() {
            if let Some(c) = composition.take() {
                c.GetRange()?.SetText(ec, 0, &[])?;
                c.EndComposition(ec)?;
            }
            return Ok(());
        }
        let c = match composition.take() {
            Some(c) => c,
            None => {
                let at = ctx.cast::<ITfInsertAtSelection>()?.InsertTextAtSelection(ec, TF_IAS_QUERYONLY, &[])?;
                let sink: ITfCompositionSink = self.svc.to_interface();
                ctx.cast::<ITfContextComposition>()?.StartComposition(ec, &at, &sink)?
            }
        };
        let range = c.GetRange()?;
        *composition = Some(c);
        range.SetText(ec, 0, &utf16(&self.preedit))?;
        move_caret_to_end(ec, ctx, &range)?;
        // where to put the candidate window
        if let Ok(view) = ctx.GetActiveView() {
            let mut rc = RECT::default();
            let mut clipped = FALSE;
            if view.GetTextExt(ec, &range, &mut rc, &mut clipped).is_ok() {
                *caret = Some(rc);
            }
        }
        Ok(())
    }
}

/// Looks for (and deletes) the empty bracket pair around the caret.
#[implement(ITfEditSession)]
struct PairSession {
    ctx: ITfContext,
    pair: ITfRange,
    delete: bool,
    found: Cell<bool>,
}

impl ITfEditSession_Impl for PairSession_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        unsafe {
            // another document of this thread may have the focus by now
            if self.pair.GetContext()?.cast::<IUnknown>()? != self.ctx.cast::<IUnknown>()? {
                return Ok(());
            }
            let range = selection(ec, &self.ctx)?;
            if !range.IsEmpty(ec)?.as_bool() || !range.IsEqualStart(ec, &self.pair, TF_ANCHOR_START)?.as_bool() {
                return Ok(());
            }
            let mut moved = 0;
            range.ShiftStart(ec, -1, &mut moved, std::ptr::null())?;
            range.ShiftEnd(ec, 1, &mut moved, std::ptr::null())?;
            if !is_empty_pair(&text_of(ec, &range)?) {
                return Ok(());
            }
            if self.delete {
                range.SetText(ec, 0, &[])?;
            }
        }
        self.found.set(true);
        Ok(())
    }
}

/// How to type `bracket` at the end of the composition, or else at the selection.
/// Plain where the application does not show us its text.
unsafe fn how_to_type(ec: u32, ctx: &ITfContext, composition: Option<&ITfComposition>, bracket: char) -> BracketEdit {
    let look = || -> Result<BracketEdit> {
        // emulated (CUAS) contexts hold only the composition, not the document
        if ctx.GetStatus()?.dwStaticFlags & TF_SS_TRANSITORY != 0 {
            return Ok(BracketEdit::Plain);
        }
        let (at, selected) = match composition {
            Some(c) => (c.GetRange()?, false),
            None => {
                let s = selection(ec, ctx)?;
                let selected = !s.IsEmpty(ec)?.as_bool();
                (s, selected)
            }
        };
        Ok(bracket_edit(bracket, next_char(ec, &at)?, selected))
    };
    look().unwrap_or(BracketEdit::Plain)
}

/// The character after `range`.
unsafe fn next_char(ec: u32, range: &ITfRange) -> Result<Next> {
    let after = range.Clone()?;
    after.Collapse(ec, TF_ANCHOR_END)?;
    let mut moved = 0;
    after.ShiftEnd(ec, 2, &mut moved, std::ptr::null())?; // 2: a surrogate pair
    if moved == 0 {
        return Ok(Next::End);
    }
    Ok(text_of(ec, &after)?.chars().next().map_or(Next::Unknown, Next::Char))
}

/// The first few characters of `range`.
unsafe fn text_of(ec: u32, range: &ITfRange) -> Result<String> {
    let mut buf = [0u16; 4];
    let mut n = 0;
    range.GetText(ec, 0, &mut buf, &mut n)?;
    Ok(String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]))
}

unsafe fn selection(ec: u32, ctx: &ITfContext) -> Result<ITfRange> {
    let mut selection = [TF_SELECTION::default()];
    let mut n = 0;
    let result = ctx.GetSelection(ec, TF_DEFAULT_SELECTION, &mut selection, &mut n);
    let [s] = selection;
    let range = ManuallyDrop::into_inner(s.range);
    result?;
    range.ok_or_else(|| E_FAIL.into())
}

unsafe fn insert_at_selection(ec: u32, ctx: &ITfContext, text: &str) -> Result<ITfRange> {
    ctx.cast::<ITfInsertAtSelection>()?.InsertTextAtSelection(ec, INSERT_TEXT_AT_SELECTION_FLAGS(0), &utf16(text))
}

/// The `by` characters before (negative) or after the end of `range`.
unsafe fn shifted_end(ec: u32, range: &ITfRange, by: i32) -> Result<ITfRange> {
    let r = range.Clone()?;
    r.Collapse(ec, TF_ANCHOR_END)?;
    if by == 0 {
        return Ok(r);
    }
    let mut moved = 0;
    if by < 0 {
        r.ShiftStart(ec, by, &mut moved, std::ptr::null())?;
    } else {
        r.ShiftEnd(ec, by, &mut moved, std::ptr::null())?;
    }
    if moved == by {
        Ok(r)
    } else {
        Err(E_FAIL.into())
    }
}

unsafe fn move_caret_to_end(ec: u32, ctx: &ITfContext, range: &ITfRange) -> Result<()> {
    move_caret(ec, ctx, range, 0).map(drop)
}

/// Put the caret `by` characters from the end of `range`; returns where it is.
unsafe fn move_caret(ec: u32, ctx: &ITfContext, range: &ITfRange, by: i32) -> Result<ITfRange> {
    let at = shifted_end(ec, range, by)?;
    at.Collapse(ec, if by < 0 { TF_ANCHOR_START } else { TF_ANCHOR_END })?;
    let selection = [TF_SELECTION {
        range: ManuallyDrop::new(Some(at.clone())),
        style: TF_SELECTIONSTYLE { ase: TF_AE_NONE, fInterimChar: FALSE },
    }];
    let result = ctx.SetSelection(ec, &selection);
    let [mut s] = selection;
    ManuallyDrop::drop(&mut s.range);
    result.map(|()| at)
}
