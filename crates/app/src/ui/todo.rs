//! Checklists in messages (`HistoryView::TodoList`).

use std::sync::Arc;

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use tdr_data::media::{TodoTask, TodoView};
use tdr_data::tdr_storage::PeerKey;

use super::info::words::{self, Lines, Run};
use super::{MainView, c, text_width, text_width_emoji};
use crate::bridge::card::{CardPeer, MessageCard};
use crate::bridge::{Command, MessageItem};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

const FONT: f32 = 13.;
const DATE_FONT: f32 = 12.;
/// `msgPadding`.
const PADDING: (f32, f32) = (11., 8.);
/// `msgFileTopMinus`: at the bubble's top the paddings are smaller.
const TOP: f32 = 8.;
/// `historyPollSubtitleSkip`, `historyPollAnswersSkip`.
const SUBTITLE_SKIP: f32 = 4.;
const TASKS_SKIP: f32 = 2.;
/// `historyChecklistTaskPadding`, `...CheckedTop`, `...BottomTop`.
const TASK: [f32; 4] = [32., 12., 0., 12.];
const CHECKED_TOP: f32 = 4.;
const FOOTER_TOP: f32 = 4.;
/// `historyPollRadio`, its opacity.
const RADIO: f32 = 18.;
const RADIO_LINE: f32 = 2.;
const RADIO_OPACITY: f32 = 0.7;
/// `mediaUnreadSize`.
const DOT: f32 = 7.;
const MAX_WIDTH: f32 = 430.;

#[derive(Clone, Debug)]
pub(super) struct TodoPlan {
    todo: TodoView,
    people: Option<Arc<MessageCard>>,
    subtitle: &'static str,
    /// It is ours or others may mark its tasks.
    marks: bool,
    forwarded: bool,
    /// Who made it, in short.
    from: String,
}

fn lines(room: f32) -> Lines {
    Lines {
        size: FONT,
        height: scale::font(FONT).height * 100. / lg(100.),
        room,
        centered: false,
        similar: false,
    }
}

/// `lng_todo_completed`.
fn status(todo: &TodoView) -> String {
    let total = todo.items.len();
    match todo.items.iter().filter(|t| t.done_by.is_some()).count() {
        0 => format!("None of {total} completed"),
        done => format!("{done} of {total} completed"),
    }
}

impl TodoPlan {
    fn person(&self, key: PeerKey) -> Option<&CardPeer> {
        match self.people.as_deref()? {
            MessageCard::People(list) => list.iter().find(|p| p.key == key),
            MessageCard::Parts(_) => None,
        }
    }

    fn title(&self) -> [Run; 1] {
        [Run::new(self.todo.title.clone()).bold()]
    }

    fn task_height(&self, task: &TodoTask, inner: f32, window: &Window) -> f32 {
        let lines = lines(inner - lg(TASK[0]));
        let count = words::count(&[Run::new(task.text.clone())], lines, window);
        lg(TASK[1]) + count as f32 * lg(lines.height) + lg(TASK[3])
    }

    fn head(&self, inner: f32, window: &Window) -> f32 {
        let lines = lines(inner);
        words::count(&self.title(), lines, window) as f32 * lg(lines.height)
            + lg(SUBTITLE_SKIP)
            + scale::font(DATE_FONT).height
            + lg(TASKS_SKIP)
    }

    pub(super) fn width(&self, window: &Window) -> f32 {
        let text = |t: &str, weight| text_width_emoji(window, t, FONT, weight).ceil() + 1.;
        let tasks = (self.todo.items.iter())
            .map(|t| {
                let name = (t.done_by.and_then(|k| self.person(k)))
                    .map_or(0., |p| text(&p.name, FontWeight::NORMAL));
                lg(TASK[0]) + text(&t.text, FontWeight::NORMAL).max(name)
            })
            .fold(0., f32::max);
        // The time stands beside the centered line at the bottom.
        let footer = text_width(window, &status(&self.todo), DATE_FONT, FontWeight::NORMAL);
        let own = (text(&self.todo.title, FontWeight::SEMIBOLD))
            .max(tasks)
            .max(footer + lg(120.));
        (own + 2. * lg(PADDING.0)).min(lg(MAX_WIDTH))
    }

    pub(super) fn height(&self, w: f32, top: bool, window: &Window) -> f32 {
        let inner = w - 2. * lg(PADDING.0);
        let tasks: f32 = (self.todo.items.iter())
            .map(|t| self.task_height(t, inner, window))
            .sum();
        let above = if top { lg(TOP) } else { 0. };
        above
            + self.head(inner, window)
            + tasks
            + lg(FOOTER_TOP)
            + scale::font(DATE_FONT).height
            + lg(PADDING.1)
    }
}

impl MainView {
    pub(super) fn todo_plan(&self, todo: &TodoView, item: &MessageItem) -> TodoPlan {
        let group = (self.selected.and_then(|k| self.chat_item(k)))
            .is_some_and(|c| c.kind == tdr_data::describe::PeerKind::Group);
        let forwarded = item.forwarded.is_some();
        TodoPlan {
            todo: todo.clone(),
            people: item.card.clone(),
            subtitle: if group && todo.others_complete {
                "Group Checklist"
            } else {
                "Checklist"
            },
            marks: !forwarded && (item.out || todo.others_complete),
            forwarded,
            from: (item.sender.as_ref().map(|s| s.0.clone()))
                .or_else(|| Some(self.chat_item(self.selected?)?.name.clone()))
                .unwrap_or_default(),
        }
    }

    pub(super) fn render_todo(
        &self,
        plan: &TodoPlan,
        (peer, id): (PeerKey, i32),
        (w, h): (f32, f32),
        (out, top): (bool, bool),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let (date_fg, file_bg, bubble, check) = if out {
            (
                p.msg_out_date_fg,
                p.msg_file_out_bg,
                p.msg_out_bg,
                p.history_file_out_icon_fg,
            )
        } else {
            (
                p.msg_in_date_fg,
                p.msg_file_in_bg,
                p.msg_in_bg,
                p.history_file_in_icon_fg,
            )
        };
        let text_fg = if out {
            p.history_text_out_fg
        } else {
            p.history_text_in_fg
        };
        let (left, inner) = (lg(PADDING.0), w - 2. * lg(PADDING.0));
        let font = scale::font(FONT);
        let date = scale::font(DATE_FONT);
        let small = move || {
            div()
                .text_size(date.size)
                .line_height(date.line_height())
                .text_color(c(date_fg))
        };
        let mut y = if top { lg(TOP) } else { 0. };
        let title = words::text(format!("todo-{id}"), &plan.title(), lines(inner), window);
        let head = div()
            .absolute()
            .left(gpui::px(left))
            .top(gpui::px(y))
            .child(title)
            .child(small().mt(px(SUBTITLE_SKIP)).child(plan.subtitle));
        y += plan.head(inner, window);
        let radio = lg(RADIO);
        let mut rows = Vec::new();
        for task in &plan.todo.items {
            let height = plan.task_height(task, inner, window);
            let person = task.done_by.and_then(|k| plan.person(k));
            let done = task.done_by.is_some();
            let circle = || {
                div()
                    .absolute()
                    .left(gpui::px(left))
                    .top(px(TASK[1]))
                    .size(gpui::px(radio))
                    .rounded_full()
            };
            let mark = match (plan.marks, done) {
                (true, false) => circle()
                    .border(px(RADIO_LINE))
                    .border_color(c(date_fg))
                    .opacity(RADIO_OPACITY),
                (true, true) => circle()
                    .bg(c(file_bg))
                    .border(px(1.))
                    .border_color(c(bubble))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::PollChoiceRight, check, window)),
                (false, true) => circle().flex().items_center().justify_center().child(icon(
                    Icon::PollChoiceRight,
                    file_bg,
                    window,
                )),
                (false, false) => circle()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(DOT)).rounded_full().bg(c(file_bg))),
            };
            let pic = (person.filter(|_| plan.marks)).map(|person| {
                let side = radio - 2. * lg(1.);
                div()
                    .absolute()
                    .left(gpui::px(left + (radio / 2.).floor() + lg(1.)))
                    .top(gpui::px(lg(TASK[1]) + lg(1.)))
                    .child(self.userpic(
                        side,
                        person.author.key,
                        person.author.photo,
                        &person.author.initials,
                        person.author.color,
                        false,
                    ))
            });
            let text_w = inner - lg(TASK[0]);
            let text = div()
                .absolute()
                .left(gpui::px(left + lg(TASK[0])))
                .top(px(if done { CHECKED_TOP } else { TASK[1] }))
                .child(words::text(
                    format!("todo-{id}-{}", task.id),
                    &[Run::new(task.text.clone())],
                    lines(text_w),
                    window,
                ));
            let name = person.map(|person| {
                div()
                    .absolute()
                    .left(gpui::px(left + lg(TASK[0])))
                    .top(gpui::px(
                        height + 2. * lg(CHECKED_TOP) - lg(TASK[3]) - font.height,
                    ))
                    .w(gpui::px(text_w))
                    .text_color(c(date_fg))
                    .child(one_line(person.name.clone()))
            });
            let (view, plan, task_id) = (self.me.clone(), plan.clone(), task.id);
            rows.push(
                div()
                    .id((
                        "todo-task",
                        (id as u32 as usize) << 8 | task_id as u8 as usize,
                    ))
                    .absolute()
                    .left_0()
                    .top(gpui::px(y))
                    .w(gpui::px(w))
                    .h(gpui::px(height))
                    .cursor_pointer()
                    .children(pic)
                    .child(mark)
                    .child(text)
                    .children(name)
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.todo_clicked((peer, id), &plan, task_id, !done, cx);
                            cx.notify();
                        });
                    }),
            );
            y += height;
        }
        let footer = small()
            .absolute()
            .left(gpui::px(left))
            .top(gpui::px(y + lg(FOOTER_TOP)))
            .w(gpui::px(inner))
            .flex()
            .justify_center()
            .child(status(&plan.todo));
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(text_fg))
            .child(head)
            .children(rows)
            .when(!plan.todo.items.is_empty(), |d| d.child(footer))
            .into_any_element()
    }

    /// `TodoList::toggleCompletion`.
    fn todo_clicked(
        &mut self,
        (peer, id): (PeerKey, i32),
        plan: &TodoPlan,
        task: i32,
        done: bool,
        cx: &mut Context<Self>,
    ) {
        if plan.forwarded {
            self.show_toast("You can't change forwarded checklists.", None);
        } else if !plan.marks {
            let text = format!(
                "{} has restricted others from marking tasks as done.",
                plan.from
            );
            self.show_toast(&text, None);
        } else if !self.have_premium(cx) {
            let text = "Only subscribers of Telegram Premium can mark tasks as done.";
            self.show_premium_toast(text, None, "Telegram Premium", 4000.);
        } else {
            let _ = self.commands.send(Command::ToggleTodo {
                peer,
                id,
                task,
                done,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_much_is_done() {
        let task = |id: i32, done: bool| TodoTask {
            id,
            text: String::new(),
            done_by: done.then(|| PeerKey::user(1)),
        };
        let mut todo = TodoView {
            title: String::new(),
            items: vec![task(1, false), task(2, false)],
            others_complete: false,
        };
        assert_eq!(status(&todo), "None of 2 completed");
        todo.items[0] = task(1, true);
        assert_eq!(status(&todo), "1 of 2 completed");
    }
}
