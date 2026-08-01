use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{Focus, Overlay},
    diagram::{self, DISPLAY_HEIGHT},
    git::{ChangeKind, TreeSign, change_symbol},
    markdown::{Block as MarkdownBlock, Document, HeadingLevel, Inline, TableAlignment},
    workspace::{FileTree, FileTreeNode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TwoPaneLayout {
    pub file_tree: Rect,
    pub preview: Rect,
}

pub fn two_pane_layout(area: Rect) -> TwoPaneLayout {
    let [file_tree, preview] =
        Layout::horizontal([Constraint::Percentage(35), Constraint::Percentage(65)]).areas(area);

    TwoPaneLayout { file_tree, preview }
}

pub struct RenderState<'a> {
    pub tree_cursor: usize,
    pub collapsed_paths: &'a HashSet<PathBuf>,
    pub git_signs: &'a HashMap<PathBuf, TreeSign>,
    pub focus: Focus,
    pub preview_scroll: usize,
    pub document: &'a Document,
    pub overlay: Option<Overlay>,
    pub query: &'a str,
    pub query_cursor: usize,
    pub overlay_results: &'a [String],
    pub selected_result: usize,
    pub rendered_diagrams: &'a HashSet<usize>,
    pub diagrams: &'a [(usize, &'a ratatui_image::sliced::SlicedProtocol)],
}

pub fn render(frame: &mut Frame<'_>, tree: &FileTree, state: RenderState<'_>) {
    let layout = two_pane_layout(frame.area());
    render_file_tree(
        frame,
        layout.file_tree,
        tree,
        state.tree_cursor,
        state.collapsed_paths,
        state.git_signs,
        state.focus == Focus::FileTree,
    );
    render_preview(
        frame,
        layout.preview,
        state.preview_scroll,
        state.focus == Focus::Preview,
        state.document,
        state.rendered_diagrams,
        state.diagrams,
    );
    if let Some(overlay) = state.overlay {
        render_overlay(
            frame,
            overlay,
            state.query,
            state.query_cursor,
            state.overlay_results,
            state.selected_result,
        );
    }
}

pub fn preview_scroll_for_block(document: &Document, block_index: usize) -> usize {
    preview_scroll_for_block_with_diagrams(document, block_index, &HashSet::new())
}

pub fn preview_scroll_for_block_with_diagrams(
    document: &Document,
    block_index: usize,
    rendered_diagrams: &HashSet<usize>,
) -> usize {
    document
        .blocks()
        .iter()
        .take(block_index)
        .enumerate()
        .map(|(index, block)| {
            let line_count = if rendered_diagrams.contains(&index) {
                usize::from(DISPLAY_HEIGHT)
            } else {
                block_lines(block).len()
            };
            line_count + 1
        })
        .sum()
}

fn render_overlay(
    frame: &mut Frame<'_>,
    overlay: Overlay,
    query: &str,
    query_cursor: usize,
    results: &[String],
    selected: usize,
) {
    let title = match overlay {
        Overlay::Toc => "Table of Contents",
        Overlay::FileSearch => "Find file",
        Overlay::PageSearch => "Find in page",
    };
    let area = centered_rect(70, 60, frame.area());
    frame.render_widget(ratatui::widgets::Clear, area);
    let mut lines = vec![Line::from(format!("> {query}"))];
    lines.extend(results.iter().enumerate().map(|(index, result)| {
        Line::from(Span::styled(
            result.clone(),
            if index == selected {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            },
        ))
    }));
    frame.render_widget(
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(title)),
        area,
    );
    if !matches!(overlay, Overlay::Toc) {
        let (x, y) = overlay_cursor_position(area, &query[..query_cursor]);
        frame.set_cursor_position((x, y));
    }
}

fn overlay_cursor_position(area: Rect, query: &str) -> (u16, u16) {
    let input_start = area.x.saturating_add(3);
    let input_end = area.right().saturating_sub(1);
    let query_width = u16::try_from(query.width()).unwrap_or(u16::MAX);
    (
        input_start.saturating_add(query_width).min(input_end),
        area.y.saturating_add(1),
    )
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - percent_y) / 2),
        Constraint::Percentage(percent_y),
        Constraint::Percentage((100 - percent_y) / 2),
    ])
    .split(area);
    Layout::horizontal([
        Constraint::Percentage((100 - percent_x) / 2),
        Constraint::Percentage(percent_x),
        Constraint::Percentage((100 - percent_x) / 2),
    ])
    .split(vertical[1])[1]
}

fn render_preview(
    frame: &mut Frame<'_>,
    area: Rect,
    preview_scroll: usize,
    is_focused: bool,
    document: &Document,
    rendered_diagrams: &HashSet<usize>,
    diagrams: &[(usize, &ratatui_image::sliced::SlicedProtocol)],
) {
    let lines = preview_lines_with_diagrams(document, rendered_diagrams);
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((preview_scroll_offset(preview_scroll), 0))
            .wrap(Wrap { trim: false })
            .block(pane_block("Preview", is_focused)),
        area,
    );
    for (block_index, protocol) in diagrams {
        let offset = preview_line_offset(document, *block_index, rendered_diagrams);
        let content_height = usize::from(area.height.saturating_sub(2));
        let is_visible = offset.saturating_add(usize::from(DISPLAY_HEIGHT)) > preview_scroll
            && offset < preview_scroll.saturating_add(content_height);
        if is_visible {
            let y = i16::try_from(offset)
                .unwrap_or(i16::MAX)
                .saturating_sub(i16::try_from(preview_scroll).unwrap_or(i16::MAX));
            let content_area = Rect::new(
                area.x.saturating_add(1),
                area.y.saturating_add(1),
                area.width.saturating_sub(2),
                area.height.saturating_sub(2),
            );
            frame.render_widget(diagram::image_widget(protocol, y), content_area);
        }
    }
}

#[cfg(test)]
fn preview_lines(document: &Document) -> Vec<Line<'static>> {
    preview_lines_with_diagrams(document, &HashSet::new())
}

fn preview_lines_with_diagrams(
    document: &Document,
    rendered_diagrams: &HashSet<usize>,
) -> Vec<Line<'static>> {
    document
        .blocks()
        .iter()
        .enumerate()
        .flat_map(|(index, block)| {
            let mut lines = Vec::new();
            if index > 0 {
                lines.push(Line::default());
            }
            if rendered_diagrams.contains(&index) {
                lines.extend((0..DISPLAY_HEIGHT).map(|_| Line::default()));
            } else {
                lines.extend(block_lines(block));
            }
            lines
        })
        .collect()
}

fn preview_line_offset(
    document: &Document,
    block_index: usize,
    rendered_diagrams: &HashSet<usize>,
) -> usize {
    document
        .blocks()
        .iter()
        .take(block_index)
        .enumerate()
        .map(|(index, block)| {
            let lines = if rendered_diagrams.contains(&index) {
                usize::from(DISPLAY_HEIGHT)
            } else {
                block_lines(block).len()
            };
            lines + 1
        })
        .sum()
}

fn block_lines(block: &MarkdownBlock) -> Vec<Line<'static>> {
    match block {
        MarkdownBlock::Heading { level, content } => heading_lines(*level, content),
        MarkdownBlock::Paragraph(content) => inline_lines(content, Style::default()),
        MarkdownBlock::CodeBlock { language, content } => {
            let mut lines = Vec::new();
            if let Some(language) = language {
                lines.push(Line::from(Span::styled(
                    language.clone(),
                    Style::default().fg(Color::DarkGray),
                )));
            }
            lines.extend(content.lines().map(|line| {
                Line::from(Span::styled(
                    line.to_owned(),
                    Style::default().fg(Color::Yellow),
                ))
            }));
            lines
        }
        MarkdownBlock::List { start, items } => items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| {
                let prefix = match (start, item.task) {
                    (_, Some(true)) => "[x] ".to_owned(),
                    (_, Some(false)) => "[ ] ".to_owned(),
                    (Some(start), None) => format!("{}. ", start + index as u64),
                    (None, None) => "• ".to_owned(),
                };
                let continuation = " ".repeat(prefix.width());
                let lines = item.blocks.iter().flat_map(block_lines).collect::<Vec<_>>();
                lines
                    .into_iter()
                    .enumerate()
                    .map(|(line_index, mut line)| {
                        line.spans.insert(
                            0,
                            Span::raw(if line_index == 0 {
                                prefix.clone()
                            } else {
                                continuation.clone()
                            }),
                        );
                        line
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
        MarkdownBlock::BlockQuote(blocks) => blocks
            .iter()
            .flat_map(block_lines)
            .map(|mut line| {
                line.spans
                    .insert(0, Span::styled("│ ", Style::default().fg(Color::DarkGray)));
                line
            })
            .collect(),
        MarkdownBlock::Table {
            header,
            rows,
            alignments,
        } => table_lines(header, rows, alignments),
        MarkdownBlock::ThematicBreak => vec![Line::from(Span::styled(
            "─".repeat(20),
            Style::default().fg(Color::DarkGray),
        ))],
        MarkdownBlock::Html(html) => vec![Line::from(Span::styled(
            html.clone(),
            Style::default().fg(Color::DarkGray),
        ))],
    }
}

fn heading_lines(level: HeadingLevel, content: &[Inline]) -> Vec<Line<'static>> {
    let color = match level {
        HeadingLevel::One => Color::Magenta,
        HeadingLevel::Two => Color::Cyan,
        HeadingLevel::Three => Color::Green,
        HeadingLevel::Four => Color::Yellow,
        HeadingLevel::Five => Color::Blue,
        HeadingLevel::Six => Color::Gray,
    };
    let title_style = Style::default().fg(color).add_modifier(Modifier::BOLD);
    let mut title = inline_lines(content, title_style);

    match level {
        HeadingLevel::One => {
            let width = inline_plain_text(content).width().max(20);
            let mut lines = vec![Line::from(Span::styled(
                "═".repeat(width),
                Style::default().fg(color),
            ))];
            lines.append(&mut title);
            lines.push(Line::from(Span::styled(
                "═".repeat(width),
                Style::default().fg(color),
            )));
            lines
        }
        HeadingLevel::Two => {
            let width = inline_plain_text(content).width().max(16);
            title.push(Line::from(Span::styled(
                "─".repeat(width),
                Style::default().fg(color),
            )));
            title
        }
        HeadingLevel::Three => title,
        HeadingLevel::Four | HeadingLevel::Five | HeadingLevel::Six => {
            title[0]
                .spans
                .insert(0, Span::styled("▸ ", Style::default().fg(color)));
            title
        }
    }
}

fn inline_lines(inlines: &[Inline], style: Style) -> Vec<Line<'static>> {
    let mut lines = vec![Vec::new()];
    for inline in inlines {
        if matches!(inline, Inline::HardBreak) {
            lines.push(Vec::new());
        } else {
            lines
                .last_mut()
                .expect("lines is never empty")
                .extend(inline_spans(inline, style));
        }
    }
    lines.into_iter().map(Line::from).collect()
}

fn inline_spans(inline: &Inline, style: Style) -> Vec<Span<'static>> {
    match inline {
        Inline::Text(value) => vec![Span::styled(value.clone(), style)],
        Inline::SoftBreak => vec![Span::styled(" ", style)],
        Inline::HardBreak => Vec::new(),
        Inline::Html(value) => vec![Span::styled(
            value.clone(),
            Style::default().fg(Color::DarkGray),
        )],
        Inline::Code(value) => vec![Span::styled(
            value.clone(),
            style.fg(Color::Yellow).add_modifier(Modifier::BOLD),
        )],
        Inline::Emphasis(content) => {
            inline_spans_for(content, style.add_modifier(Modifier::ITALIC))
        }
        Inline::Strong(content) => inline_spans_for(content, style.add_modifier(Modifier::BOLD)),
        Inline::Strikethrough(content) => {
            inline_spans_for(content, style.add_modifier(Modifier::CROSSED_OUT))
        }
        Inline::Link { content, .. } => inline_spans_for(content, link_style(style)),
        Inline::Autolink(destination) => vec![Span::styled(destination.clone(), link_style(style))],
        Inline::Image { alt, .. } => {
            let mut spans = vec![Span::styled(
                "[image: ",
                Style::default().fg(Color::DarkGray),
            )];
            spans.extend(inline_spans_for(alt, style));
            spans.push(Span::styled("]", Style::default().fg(Color::DarkGray)));
            spans
        }
    }
}

fn inline_spans_for(inlines: &[Inline], style: Style) -> Vec<Span<'static>> {
    inlines
        .iter()
        .flat_map(|inline| inline_spans(inline, style))
        .collect()
}

fn link_style(style: Style) -> Style {
    style.fg(Color::Blue).add_modifier(Modifier::UNDERLINED)
}

fn preview_scroll_offset(scroll: usize) -> u16 {
    u16::try_from(scroll).unwrap_or(u16::MAX)
}

fn table_lines(
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    alignments: &[TableAlignment],
) -> Vec<Line<'static>> {
    let column_count = std::iter::once(header.len())
        .chain(rows.iter().map(Vec::len))
        .max()
        .unwrap_or(0);
    if column_count == 0 {
        return Vec::new();
    }

    let all_rows = std::iter::once(header).chain(rows.iter().map(Vec::as_slice));
    let widths = (0..column_count)
        .map(|column| {
            all_rows
                .clone()
                .filter_map(|row| row.get(column))
                .map(|cell| inline_plain_text(cell).width())
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();

    let mut lines = vec![table_border('┌', '┬', '┐', &widths)];
    lines.push(table_row(header, &widths, alignments, true));
    lines.push(table_border('├', '┼', '┤', &widths));
    lines.extend(
        rows.iter()
            .map(|row| table_row(row, &widths, alignments, false)),
    );
    lines.push(table_border('└', '┴', '┘', &widths));
    lines
}

fn table_border(left: char, divider: char, right: char, widths: &[usize]) -> Line<'static> {
    Line::from(Span::styled(
        format!(
            "{left}{}{right}",
            widths
                .iter()
                .map(|width| "─".repeat(width + 2))
                .collect::<Vec<_>>()
                .join(&divider.to_string())
        ),
        Style::default().fg(Color::DarkGray),
    ))
}

fn table_row(
    row: &[Vec<Inline>],
    widths: &[usize],
    alignments: &[TableAlignment],
    is_header: bool,
) -> Line<'static> {
    let cell_style = if is_header {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let mut spans = vec![Span::styled("│", Style::default().fg(Color::DarkGray))];
    for (column, width) in widths.iter().enumerate() {
        let text = row
            .get(column)
            .map_or_else(String::new, |cell| inline_plain_text(cell));
        let padding = width.saturating_sub(text.width());
        let (left, right) = match alignments
            .get(column)
            .copied()
            .unwrap_or(TableAlignment::None)
        {
            TableAlignment::Right => (padding, 0),
            TableAlignment::Center => (padding / 2, padding - padding / 2),
            _ => (0, padding),
        };
        spans.push(Span::raw(" ".repeat(left + 1)));
        spans.push(Span::styled(text, cell_style));
        spans.push(Span::raw(" ".repeat(right + 1)));
        spans.push(Span::styled("│", Style::default().fg(Color::DarkGray)));
    }
    Line::from(spans)
}

fn inline_plain_text(inlines: &[Inline]) -> String {
    inlines.iter().fold(String::new(), |mut text, inline| {
        match inline {
            Inline::Text(value) => text.push_str(value),
            Inline::Autolink(value) | Inline::Code(value) => text.push_str(value),
            Inline::Link { content, .. }
            | Inline::Emphasis(content)
            | Inline::Strong(content)
            | Inline::Strikethrough(content) => text.push_str(&inline_plain_text(content)),
            Inline::Image { alt, .. } => {
                text.push_str("[image: ");
                text.push_str(&inline_plain_text(alt));
                text.push(']');
            }
            Inline::SoftBreak => text.push(' '),
            Inline::HardBreak => text.push('\n'),
            Inline::Html(value) => text.push_str(value),
        }
        text
    })
}

fn render_file_tree(
    frame: &mut Frame<'_>,
    area: Rect,
    tree: &FileTree,
    tree_cursor: usize,
    collapsed_paths: &HashSet<PathBuf>,
    git_signs: &HashMap<PathBuf, TreeSign>,
    is_focused: bool,
) {
    let rows = file_tree_rows_with_git_signs(tree, collapsed_paths, git_signs);
    let scroll = file_tree_scroll(tree_cursor, area.height.saturating_sub(2));
    let lines = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| row.into_line(index == tree_cursor))
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((scroll, 0))
            .block(pane_block("Files", is_focused)),
        area,
    );
}

fn pane_block(title: &str, is_focused: bool) -> Block<'_> {
    let style = if is_focused {
        Style::default().fg(ratatui::style::Color::Cyan)
    } else {
        Style::default()
    };
    Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(style)
}

#[derive(Debug, PartialEq, Eq)]
pub struct FileTreeRow {
    pub path: PathBuf,
    pub file_index: Option<usize>,
    pub is_collapsible: bool,
    git_gutter: GitGutter,
    label: String,
}

/// Stands in for the porcelain letter when only the descendants of a row changed.
const DESCENDANT_SYMBOL: char = '•';

impl FileTreeRow {
    fn into_line(self, is_selected: bool) -> Line<'static> {
        // A background keeps the porcelain colors readable; REVERSED would turn
        // them into blocks of color on the cursor row.
        let style = if is_selected {
            Style::default().bg(Color::DarkGray)
        } else {
            Style::default()
        };

        let mut spans = git_gutter_spans(self.git_gutter, style);
        spans.push(Span::styled(self.label, style));
        Line::from(spans)
    }
}

/// The two porcelain columns of one row, plus a separator, at a fixed offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GitGutter {
    index: GitCell,
    worktree: GitCell,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GitCell {
    #[default]
    Empty,
    Change(ChangeKind),
    Descendants(ChangeKind),
}

impl GitGutter {
    fn new(own: Option<TreeSign>, descendants: DescendantSign) -> Self {
        Self {
            index: GitCell::new(own.and_then(|sign| sign.index), descendants.index_summary()),
            worktree: GitCell::new(
                own.and_then(|sign| sign.worktree),
                descendants.worktree_summary(),
            ),
        }
    }
}

impl GitCell {
    fn new(own: Option<ChangeKind>, descendants: Option<ChangeKind>) -> Self {
        match (own, descendants) {
            (Some(kind), _) => Self::Change(kind),
            (None, Some(kind)) => Self::Descendants(kind),
            (None, None) => Self::Empty,
        }
    }
}

/// Merged status of everything below a row, used for collapsed and off-screen changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DescendantSign {
    staged: bool,
    unstaged: bool,
    conflicted: bool,
}

impl DescendantSign {
    fn merge(&mut self, sign: TreeSign) {
        if sign.index == Some(ChangeKind::Conflicted)
            || sign.worktree == Some(ChangeKind::Conflicted)
        {
            self.conflicted = true;
            return;
        }
        // An untracked file fills both porcelain columns but stages nothing.
        if sign.index.is_some_and(|kind| kind != ChangeKind::Untracked) {
            self.staged = true;
        }
        if sign.worktree.is_some() {
            self.unstaged = true;
        }
    }

    fn index_summary(self) -> Option<ChangeKind> {
        self.summary(self.staged)
    }

    fn worktree_summary(self) -> Option<ChangeKind> {
        self.summary(self.unstaged)
    }

    fn summary(self, has_change: bool) -> Option<ChangeKind> {
        match (self.conflicted, has_change) {
            (true, _) => Some(ChangeKind::Conflicted),
            (false, true) => Some(ChangeKind::Modified),
            (false, false) => None,
        }
    }
}

fn descendant_sign(
    nodes: &[FileTreeNode],
    git_signs: &HashMap<PathBuf, TreeSign>,
) -> DescendantSign {
    let mut summary = DescendantSign::default();
    collect_descendant_sign(nodes, git_signs, &mut summary);
    summary
}

fn collect_descendant_sign(
    nodes: &[FileTreeNode],
    git_signs: &HashMap<PathBuf, TreeSign>,
    summary: &mut DescendantSign,
) {
    for node in nodes {
        if let Some(sign) = git_signs.get(node.path()) {
            summary.merge(*sign);
        }
        collect_descendant_sign(node.children(), git_signs, summary);
    }
}

fn git_gutter_spans(gutter: GitGutter, style: Style) -> Vec<Span<'static>> {
    vec![
        git_cell_span(gutter.index, true, style),
        git_cell_span(gutter.worktree, false, style),
        Span::styled(" ", style),
    ]
}

fn git_cell_span(cell: GitCell, is_index: bool, style: Style) -> Span<'static> {
    let (symbol, style) = match cell {
        GitCell::Empty => return Span::styled(" ", style),
        GitCell::Change(kind) => (
            change_symbol(kind),
            style
                .fg(git_sign_color(kind, is_index))
                .add_modifier(Modifier::BOLD),
        ),
        GitCell::Descendants(kind) => (DESCENDANT_SYMBOL, style.fg(git_sign_color(kind, is_index))),
    };
    Span::styled(symbol.to_string(), style)
}

fn git_sign_color(kind: ChangeKind, is_index: bool) -> Color {
    match kind {
        ChangeKind::Conflicted => Color::Magenta,
        ChangeKind::Untracked => Color::Red,
        _ if is_index => Color::Green,
        _ => Color::Red,
    }
}

pub fn file_tree_rows(tree: &FileTree, collapsed_paths: &HashSet<PathBuf>) -> Vec<FileTreeRow> {
    file_tree_rows_with_git_signs(tree, collapsed_paths, &HashMap::new())
}

pub fn file_tree_rows_with_git_signs(
    tree: &FileTree,
    collapsed_paths: &HashSet<PathBuf>,
    git_signs: &HashMap<PathBuf, TreeSign>,
) -> Vec<FileTreeRow> {
    let mut rows = Vec::new();
    let mut file_index = 0;
    append_tree_rows(
        tree.root().children(),
        0,
        &mut file_index,
        collapsed_paths,
        git_signs,
        &mut rows,
    );
    rows
}

fn append_tree_rows(
    nodes: &[FileTreeNode],
    depth: usize,
    file_index: &mut usize,
    collapsed_paths: &HashSet<PathBuf>,
    git_signs: &HashMap<PathBuf, TreeSign>,
    rows: &mut Vec<FileTreeRow>,
) {
    for node in nodes {
        let indent = "  ".repeat(depth);
        match node {
            FileTreeNode::Directory { name, children, .. } => {
                let path = node.path().to_path_buf();
                let is_collapsed = collapsed_paths.contains(&path);
                rows.push(FileTreeRow {
                    label: format!(
                        "{indent}{} {}/",
                        if is_collapsed { "▸" } else { "▾" },
                        name.to_string_lossy()
                    ),
                    path,
                    file_index: None,
                    is_collapsible: !children.is_empty(),
                    git_gutter: GitGutter::new(None, descendant_sign(children, git_signs)),
                });
                if !is_collapsed {
                    append_tree_rows(
                        children,
                        depth + 1,
                        file_index,
                        collapsed_paths,
                        git_signs,
                        rows,
                    );
                } else {
                    *file_index += node.file_count();
                }
            }
            FileTreeNode::Page { name, children, .. } => {
                let path = node.path().to_path_buf();
                let is_collapsed = collapsed_paths.contains(&path);
                rows.push(FileTreeRow {
                    label: format!(
                        "{indent}{} {}",
                        if is_collapsed { "▸" } else { "▾" },
                        name.to_string_lossy()
                    ),
                    file_index: Some(*file_index),
                    is_collapsible: !children.is_empty(),
                    git_gutter: GitGutter::new(
                        git_signs.get(&path).copied(),
                        descendant_sign(children, git_signs),
                    ),
                    path,
                });
                *file_index += 1;
                if !is_collapsed {
                    append_tree_rows(
                        children,
                        depth + 1,
                        file_index,
                        collapsed_paths,
                        git_signs,
                        rows,
                    );
                } else {
                    *file_index += node.file_count().saturating_sub(1);
                }
            }
            FileTreeNode::File { name, .. } => {
                let path = node.path().to_path_buf();
                rows.push(FileTreeRow {
                    label: format!("{indent}  {}", name.to_string_lossy()),
                    file_index: Some(*file_index),
                    is_collapsible: false,
                    git_gutter: GitGutter::new(
                        git_signs.get(&path).copied(),
                        DescendantSign::default(),
                    ),
                    path,
                });
                *file_index += 1;
            }
        }
    }
}

fn file_tree_scroll(tree_cursor: usize, viewport_height: u16) -> u16 {
    u16::try_from(tree_cursor.saturating_sub(usize::from(viewport_height.saturating_sub(1))))
        .unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::{
        file_tree_rows, file_tree_rows_with_git_signs, file_tree_scroll, git_sign_color,
        overlay_cursor_position, preview_lines, preview_scroll_for_block,
        preview_scroll_for_block_with_diagrams, preview_scroll_offset, two_pane_layout,
    };
    use crate::diagram::DISPLAY_HEIGHT;
    use crate::git::{ChangeKind, TreeSign};
    use crate::markdown::parse;
    use crate::workspace::FileTree;
    use ratatui::{
        layout::Rect,
        style::{Color, Modifier},
    };
    use std::{
        collections::{HashMap, HashSet},
        path::PathBuf,
    };

    #[test]
    fn splits_the_available_width_between_file_tree_and_preview() {
        let layout = two_pane_layout(Rect::new(4, 2, 100, 30));

        assert_eq!(layout.file_tree, Rect::new(4, 2, 35, 30));
        assert_eq!(layout.preview, Rect::new(39, 2, 65, 30));
    }

    #[test]
    fn keeps_panes_within_a_narrow_area_without_overlap() {
        let area = Rect::new(0, 0, 1, 10);
        let layout = two_pane_layout(area);

        assert_eq!(layout.file_tree.x, area.x);
        assert_eq!(layout.preview.right(), area.right());
        assert_eq!(layout.file_tree.right(), layout.preview.x);
        assert_eq!(layout.file_tree.height, area.height);
        assert_eq!(layout.preview.height, area.height);
    }

    #[test]
    fn renders_directories_and_files_as_tree_rows() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![root.join("guide/setup.md"), root.join("README.md")],
        )
        .unwrap();

        let rows = file_tree_rows(&tree, &HashSet::new());

        assert_eq!(rows[0].label, "  README.md");
        assert_eq!(rows[0].file_index, Some(0));
        assert_eq!(rows[1].label, "▾ guide/");
        assert!(rows[1].is_collapsible);
        assert_eq!(rows[2].label, "    setup.md");
        assert_eq!(rows[2].file_index, Some(1));
    }

    #[test]
    fn renders_git_porcelain_signs_in_a_dedicated_gutter_column() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![
                root.join("guide.md"),
                root.join("guide/child.md"),
                root.join("plain.md"),
            ],
        )
        .unwrap();
        let git_signs = HashMap::from([
            (
                root.join("guide.md"),
                TreeSign {
                    index: Some(ChangeKind::Added),
                    worktree: Some(ChangeKind::Modified),
                },
            ),
            (
                root.join("guide/child.md"),
                TreeSign {
                    index: Some(ChangeKind::Untracked),
                    worktree: Some(ChangeKind::Untracked),
                },
            ),
        ]);

        let lines = rendered_rows(&tree, &git_signs);

        assert_eq!(line_text(&lines[0]), "AM ▾ guide.md");
        assert_eq!(line_text(&lines[1]), "??     child.md");
        assert_eq!(line_text(&lines[2]), "     plain.md");
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Green));
        assert_eq!(lines[0].spans[1].style.fg, Some(Color::Red));
        assert_eq!(lines[1].spans[0].style.fg, Some(Color::Red));
        assert_eq!(lines[1].spans[1].style.fg, Some(Color::Red));
        assert_eq!(lines[2].spans[0].content, " ");
        assert_eq!(lines[2].spans[0].style.fg, None);
    }

    #[test]
    fn summarizes_descendant_changes_on_collapsible_rows() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![
                root.join("conflict/both.md"),
                root.join("notes/todo.md"),
                root.join("plain.md"),
            ],
        )
        .unwrap();
        let git_signs = HashMap::from([
            (
                root.join("conflict/both.md"),
                TreeSign {
                    index: Some(ChangeKind::Conflicted),
                    worktree: Some(ChangeKind::Conflicted),
                },
            ),
            (
                root.join("notes/todo.md"),
                TreeSign {
                    index: Some(ChangeKind::Modified),
                    worktree: None,
                },
            ),
        ]);

        let lines = rendered_rows(&tree, &git_signs);

        assert_eq!(line_text(&lines[0]), "•• ▾ conflict/");
        assert_eq!(line_text(&lines[2]), "•  ▾ notes/");
        assert_eq!(line_text(&lines[3]), "M      todo.md");
        assert_eq!(line_text(&lines[4]), "     plain.md");
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Magenta));
        assert_eq!(lines[0].spans[1].style.fg, Some(Color::Magenta));
        assert_eq!(lines[2].spans[0].style.fg, Some(Color::Green));
        assert_eq!(lines[2].spans[1].content, " ");
        // The summary stays lighter than a row with its own change.
        assert!(
            !lines[2].spans[0]
                .style
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            lines[3].spans[0]
                .style
                .add_modifier
                .contains(Modifier::BOLD)
        );
    }

    #[test]
    fn ignores_untracked_descendants_in_the_staged_summary() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(&root, vec![root.join("notes/draft.md")]).unwrap();
        let git_signs = HashMap::from([(
            root.join("notes/draft.md"),
            TreeSign {
                index: Some(ChangeKind::Untracked),
                worktree: Some(ChangeKind::Untracked),
            },
        )]);

        let lines = rendered_rows(&tree, &git_signs);

        assert_eq!(line_text(&lines[0]), " • ▾ notes/");
        assert_eq!(lines[0].spans[1].style.fg, Some(Color::Red));
    }

    #[test]
    fn highlights_the_selected_row_without_dropping_the_sign_colors() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(&root, vec![root.join("guide.md")]).unwrap();
        let git_signs = HashMap::from([(
            root.join("guide.md"),
            TreeSign {
                index: None,
                worktree: Some(ChangeKind::Modified),
            },
        )]);

        let rows = file_tree_rows_with_git_signs(&tree, &HashSet::new(), &git_signs);
        let line = rows.into_iter().next().unwrap().into_line(true);

        assert!(
            line.spans
                .iter()
                .all(|span| span.style.bg == Some(Color::DarkGray))
        );
        assert!(
            line.spans
                .iter()
                .all(|span| !span.style.add_modifier.contains(Modifier::REVERSED))
        );
        assert_eq!(line.spans[1].style.fg, Some(Color::Red));
    }

    #[test]
    fn colors_conflicts_apart_from_staged_and_unstaged_changes() {
        assert_eq!(git_sign_color(ChangeKind::Conflicted, true), Color::Magenta);
        assert_eq!(git_sign_color(ChangeKind::Deleted, true), Color::Green);
        assert_eq!(git_sign_color(ChangeKind::Deleted, false), Color::Red);
    }

    fn rendered_rows(
        tree: &FileTree,
        git_signs: &HashMap<PathBuf, TreeSign>,
    ) -> Vec<ratatui::text::Line<'static>> {
        file_tree_rows_with_git_signs(tree, &HashSet::new(), git_signs)
            .into_iter()
            .map(|row| row.into_line(false))
            .collect()
    }

    #[test]
    fn hides_descendants_of_a_collapsed_tree_row() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![root.join("guide/setup.md"), root.join("README.md")],
        )
        .unwrap();
        let guide_path = root.join("guide");
        let collapsed_paths = HashSet::from([guide_path]);

        let rows = file_tree_rows(&tree, &collapsed_paths);

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].label, "▸ guide/");
    }

    #[test]
    fn keeps_absolute_file_indexes_after_collapsing_a_directory() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![
                root.join("alpha/first.md"),
                root.join("alpha/second.md"),
                root.join("zeta.md"),
            ],
        )
        .unwrap();
        let rows = file_tree_rows(&tree, &HashSet::from([root.join("alpha")]));

        assert_eq!(rows[1].label, "  zeta.md");
        assert_eq!(rows[1].file_index, Some(2));
    }

    #[test]
    fn keeps_absolute_file_indexes_after_collapsing_a_page_tree() {
        let root = PathBuf::from("workspace");
        let tree = FileTree::from_files(
            &root,
            vec![
                root.join("guide.md"),
                root.join("guide/child.md"),
                root.join("zeta.md"),
            ],
        )
        .unwrap();
        let rows = file_tree_rows(&tree, &HashSet::from([root.join("guide.md")]));

        assert_eq!(rows[1].label, "  zeta.md");
        assert_eq!(rows[1].file_index, Some(2));
    }

    #[test]
    fn scrolls_the_tree_when_the_cursor_exceeds_the_viewport() {
        assert_eq!(file_tree_scroll(0, 5), 0);
        assert_eq!(file_tree_scroll(4, 5), 0);
        assert_eq!(file_tree_scroll(5, 5), 1);
    }

    #[test]
    fn clamps_preview_scroll_to_the_terminal_coordinate_range() {
        assert_eq!(preview_scroll_offset(12), 12);
        assert_eq!(preview_scroll_offset(usize::MAX), u16::MAX);
    }

    #[test]
    fn offsets_the_preview_for_the_blank_line_before_a_later_block() {
        let document = parse("first\n\nsecond");

        assert_eq!(preview_scroll_for_block(&document, 0), 0);
        assert_eq!(preview_scroll_for_block(&document, 1), 2);
    }

    #[test]
    fn offsets_blocks_after_rendered_diagrams_using_the_reserved_height() {
        let document = parse("before\n\n```mermaid\nflowchart TD\nA --> B\n```\n\nafter");
        let rendered_diagrams = HashSet::from([1]);

        assert_eq!(
            preview_scroll_for_block_with_diagrams(&document, 2, &rendered_diagrams),
            1 + 1 + usize::from(DISPLAY_HEIGHT) + 1
        );
    }

    #[test]
    fn positions_the_input_cursor_after_wide_characters() {
        let area = Rect::new(10, 4, 20, 8);

        assert_eq!(overlay_cursor_position(area, "日本"), (17, 5));
        assert_eq!(overlay_cursor_position(area, &"x".repeat(30)), (29, 5));
    }

    #[test]
    fn renders_markdown_as_a_preview_without_source_markers() {
        let document = parse(
            "# Title\n\nfirst line\nsecond line\n\n| Name | Value |\n| --- | --- |\n| DocSail | TUI |",
        );
        let lines = preview_lines(&document)
            .iter()
            .map(line_text)
            .collect::<Vec<_>>();

        assert_eq!(lines[0], "════════════════════");
        assert_eq!(lines[1], "Title");
        assert_eq!(lines[2], "════════════════════");
        assert_eq!(lines[4], "first line second line");
        assert_eq!(lines[6], "┌─────────┬───────┐");
        assert_eq!(lines[7], "│ Name    │ Value │");
        assert!(lines.iter().all(|line| !line.starts_with("# ")));
        assert!(lines.iter().all(|line| !line.starts_with("| ")));
    }

    #[test]
    fn renders_unordered_ordered_and_task_lists() {
        let document = parse("- first\n- second\n\n1. one\n2. two\n\n- [x] done\n- [ ] remaining");
        let lines = preview_lines(&document)
            .iter()
            .map(line_text)
            .collect::<Vec<_>>();

        assert_eq!(
            lines,
            [
                "• first",
                "• second",
                "",
                "1. one",
                "2. two",
                "",
                "[x] done",
                "[ ] remaining",
            ]
        );
    }

    #[test]
    fn differentiates_heading_levels_without_markdown_markers() {
        let document = parse("# One\n\n## Two\n\n### Three\n\n#### Four");
        let rendered = preview_lines(&document);
        let lines = rendered.iter().map(line_text).collect::<Vec<_>>();

        assert_eq!(lines[1], "One");
        assert_eq!(lines[4], "Two");
        assert_eq!(lines[5], "────────────────");
        assert_eq!(lines[7], "Three");
        assert_eq!(lines[9], "▸ Four");
        assert!(lines.iter().all(|line| !line.starts_with("#")));
        assert_eq!(rendered[1].spans[0].style.fg, Some(Color::Magenta));
        assert_eq!(rendered[4].spans[0].style.fg, Some(Color::Cyan));
        assert_eq!(rendered[7].spans[0].style.fg, Some(Color::Green));
        assert_eq!(rendered[9].spans[0].style.fg, Some(Color::Yellow));
    }

    fn line_text(line: &ratatui::text::Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }
}
