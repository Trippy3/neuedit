//! The clause that an input method is converting.
//!
//! macOS gives the text being composed with attributes, and GPUI keeps only the text. So its
//! view's `setMarkedText:selectedRange:replacementRange:` is wrapped here, to note the clause
//! before GPUI goes on as ever. Should GPUI name things differently one day, no clause is
//! found, and composing works as it does without this.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use ne_core::clause::converted;
use objc2::ffi::{class_getInstanceMethod, method_setImplementation};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{NSMarkedClauseSegmentAttributeName, NSUnderlineStyleAttributeName};
use objc2_foundation::{NSArray, NSAttributedString, NSRange};

/// The class of GPUI's view, which takes the text.
const VIEW: &std::ffi::CStr = c"GPUIView";

type SetMarkedText = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, NSRange, NSRange);
type ValidAttributes = extern "C-unwind" fn(&AnyObject, Sel) -> *mut AnyObject;

// Input comes on the main thread, where all of this runs.
thread_local! {
    static GPUI: Cell<Option<SetMarkedText>> = const { Cell::new(None) };
    static CLAUSE: RefCell<Option<Range<usize>>> = const { RefCell::new(None) };
}

/// From now on, note the clauses.
pub fn init() {
    let Some(view) = AnyClass::get(VIEW) else {
        return;
    };
    // SAFETY: Both functions have the arguments and results of the methods that they stand in
    // for, by `NSTextInputClient`. What GPUI had for the first is of its type, too.
    unsafe {
        let marked =
            class_getInstanceMethod(view, sel!(setMarkedText:selectedRange:replacementRange:));
        let valid = class_getInstanceMethod(view, sel!(validAttributesForMarkedText));
        if marked.is_null() || valid.is_null() {
            return;
        }
        let ours = std::mem::transmute::<SetMarkedText, Imp>(set_marked_text);
        let gpui = method_setImplementation(marked, ours);
        GPUI.set(gpui.map(|gpui| std::mem::transmute::<Imp, SetMarkedText>(gpui)));
        let ours = std::mem::transmute::<ValidAttributes, Imp>(valid_attributes);
        method_setImplementation(valid, ours);
    }
}

/// The clause being converted, in UTF-16 units from the start of the text being composed.
/// Only means something while there is such a text.
pub fn clause() -> Option<Range<usize>> {
    CLAUSE.with_borrow(Clone::clone)
}

extern "C-unwind" fn set_marked_text(
    view: &AnyObject,
    selector: Sel,
    text: *mut AnyObject,
    selected: NSRange,
    replaced: NSRange,
) {
    // SAFETY: macOS gives a string, with attributes or without, that lives for this call.
    let attributed = unsafe { text.as_ref() }.and_then(|text| text.downcast_ref());
    CLAUSE.set(attributed.and_then(|text| converted(underlines(text))));
    if let Some(gpui) = GPUI.get() {
        gpui(view, selector, text, selected, replaced);
    }
}

/// The parts of `text` by their underline. A part without one counts as 0.
fn underlines(text: &NSAttributedString) -> Vec<(Range<usize>, isize)> {
    let whole = NSRange::new(0, text.length());
    let mut runs = Vec::new();
    let mut at = 0;
    while at < whole.length {
        let mut part = NSRange::new(at, 0);
        // SAFETY: `at` is inside the text, and `part` is there to be written to. The value of
        // this attribute is a number.
        let style = unsafe {
            text.attribute_atIndex_longestEffectiveRange_inRange(
                NSUnderlineStyleAttributeName,
                at,
                &mut part,
                whole,
            )
            .map_or(0, |style| msg_send![&*style, integerValue])
        };
        let end = part.end().max(at + 1);
        runs.push((at..end, style));
        at = end;
    }
    runs
}

/// What the text may come with: an input method need not send what a view does not take.
extern "C-unwind" fn valid_attributes(_: &AnyObject, _: Sel) -> *mut AnyObject {
    // SAFETY: Both are constants of AppKit.
    let names = unsafe {
        [
            NSUnderlineStyleAttributeName,
            NSMarkedClauseSegmentAttributeName,
        ]
    };
    Retained::autorelease_return(NSArray::from_slice(&names)).cast()
}
