//! Scrollable TUI report screen for Solver (Решатель).
//!
//! Displays:
//! 1. Verdict banner + summary + elapsed time
//! 2. Per-domain diagnoses with color-coded block codes (`[A1]`, `[B1]`, `[C1]`, `[C5]`, `[OK]`)
//! 3. Tactics tested and pass counts
//! 4. Verified Auto-Fixes (applied with `Enter`)
//! 5. Manual Advice blocks (DoH, IPv6, IP blackhole, QUIC, Voice)

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use zapret_wrapper::solver::{BlockGroup, SolverReport, SolverVerdict};

use crate::theme::Theme;

use super::frame;

pub fn render(f: &mut Frame, area: Rect, report: &SolverReport, scroll: &mut usize) {
    let title = format!(
        " {} — {} ",
        rust_i18n::t!("tui_title_solver_results"),
        report.preset_name
    );
    let block = frame(Some(Span::styled(title, Theme::title())));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let lines = build_lines(report);
    let max_scroll = lines.len().saturating_sub(inner.height as usize);
    if *scroll > max_scroll {
        *scroll = max_scroll;
    }

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((*scroll as u16, 0));
    f.render_widget(paragraph, inner);
}

fn build_lines(report: &SolverReport) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();

    // 1. Verdict banner
    let verdict_style = match report.verdict {
        SolverVerdict::AlreadyWorking | SolverVerdict::Solved => Theme::ok().add_modifier(Modifier::BOLD),
        SolverVerdict::PartiallySolved | SolverVerdict::ManualActionRequired => {
            Theme::warn().add_modifier(Modifier::BOLD)
        }
        SolverVerdict::Unsolved | SolverVerdict::Cancelled => Theme::bad().add_modifier(Modifier::BOLD),
    };

    lines.push(Line::from(vec![
        Span::styled(format!(" {} ", report.verdict.label()), verdict_style),
        Span::styled(
            format!(
                " ({}/{} • {}s)",
                report.verified_passed, report.verified_total, report.elapsed_secs
            ),
            Theme::muted(),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        format!(" {}", report.summary),
        Style::default().fg(Color::White),
    )));
    lines.push(Line::from(Span::styled(
        format!(" [d] {}", rust_i18n::t!("solver_hint_dump")),
        Theme::accent(),
    )));
    lines.push(Line::from(""));

    // 2. Per-domain diagnoses
    lines.push(Line::from(Span::styled(
        format!(" ▸ {}", rust_i18n::t!("solver_section_diagnoses")),
        Theme::heading(),
    )));
    for d in &report.diagnoses {
        let code_style = match d.primary_symptom.group() {
            BlockGroup::None => Theme::ok(),
            BlockGroup::Dns => Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            BlockGroup::Network => Theme::bad().add_modifier(Modifier::BOLD),
            BlockGroup::Dpi => Theme::warn().add_modifier(Modifier::BOLD),
            BlockGroup::Local => Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD),
        };
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(format!("[{}]", d.primary_symptom.code()), code_style),
            Span::raw(" "),
            Span::styled(
                d.domain.clone(),
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" — "),
            Span::styled(d.primary_symptom.label(), code_style),
        ]));
        if !d.detail.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("        {}", d.detail),
                Theme::muted(),
            )));
        }
    }
    lines.push(Line::from(""));

    // 3. Auto-fixes
    if !report.auto_fixes.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" ▸ {}", rust_i18n::t!("solver_section_fixes")),
            Theme::ok().add_modifier(Modifier::BOLD),
        )));
        for fix in &report.auto_fixes {
            lines.push(Line::from(vec![
                Span::styled("   ✔ ", Theme::ok()),
                Span::styled(fix.describe(), Style::default().fg(Color::White)),
            ]));
        }
        lines.push(Line::from(Span::styled(
            format!("   [Enter] {}", rust_i18n::t!("solver_hint_apply")),
            Theme::accent().add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(""));
    }

    // 4. Manual advice
    if !report.manual_advice.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" ▸ {}", rust_i18n::t!("solver_section_advice")),
            Theme::warn().add_modifier(Modifier::BOLD),
        )));
        for adv in &report.manual_advice {
            lines.push(Line::from(Span::styled(
                format!("   • {}", adv.title),
                Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )));
            for step in &adv.steps {
                lines.push(Line::from(Span::styled(
                    format!("     - {}", step),
                    Style::default().fg(Color::White),
                )));
            }
        }
        lines.push(Line::from(""));
    }

    // 5. Tactics tested
    if !report.attempts.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" ▸ {}", rust_i18n::t!("solver_section_tactics")),
            Theme::heading(),
        )));
        for a in &report.attempts {
            let style = if a.passed == a.total && a.total > 0 {
                Theme::ok()
            } else if a.passed > 0 {
                Theme::warn()
            } else {
                Theme::muted()
            };
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(format!("{}/{}", a.passed, a.total), style),
                Span::raw("  "),
                Span::styled(a.name.clone(), Style::default().fg(Color::White)),
                Span::styled(format!("  ({})", a.detail), Theme::muted()),
            ]));
        }
    }

    lines
}
