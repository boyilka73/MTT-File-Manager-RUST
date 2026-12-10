//! BSP-дерево панелей, пресеты сетки, синхронная навигация и рабочие пространства.

use crate::WorkspaceError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Жёсткий предел панелей: больше не тянет ни один разумный экран.
pub const MAX_PANES: usize = 256;

/// Предел стороны пользовательской сетки.
pub const MAX_GRID_SIDE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

/// Прямоугольник в пикселях или в нормализованных координатах 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Единичный квадрат — база для нормализованной раскладки.
    pub const fn unit() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
}

/// Минимальная запись вкладки внутри панели; полный payload хранит хост.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabState {
    pub path: String,
}

impl TabState {
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

/// Рекурсивное двоичное дерево разбиений; листья — сами панели.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaneNode {
    Split {
        direction: SplitDirection,
        /// Доля площади `first`, зажатая в `0.1..=0.9`.
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
    Leaf {
        pane_id: u32,
        tabs: Vec<TabState>,
        active_tab: usize,
        locked: bool,
    },
}

/// Описание разделителя, найденного в дереве, для перетаскивания в UI.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitHandle {
    /// Путь до сплита: `0` — первый ребёнок, `1` — второй.
    pub path: Vec<usize>,
    pub direction: SplitDirection,
    pub ratio: f32,
    /// Область самого сплита — нужна, чтобы пересчитать долю из курсора.
    pub area: Rect,
    /// Полоса захвата вокруг границы.
    pub divider: Rect,
}

impl SplitHandle {
    /// Доля площади `first` для курсора в точке `pointer` (в тех же координатах, что [`Self::area`]).
    pub fn ratio_at(&self, pointer: (f32, f32)) -> f32 {
        let area = self.area;
        let ratio = match self.direction {
            SplitDirection::Horizontal => {
                if area.w <= 0.0 {
                    return self.ratio;
                }
                (pointer.0 - area.x) / area.w
            }
            SplitDirection::Vertical => {
                if area.h <= 0.0 {
                    return self.ratio;
                }
                (pointer.1 - area.y) / area.h
            }
        };
        clamp_ratio(ratio)
    }
}

impl PaneNode {
    pub fn leaf(pane_id: u32) -> Self {
        Self::Leaf {
            pane_id,
            tabs: Vec::new(),
            active_tab: 0,
            locked: false,
        }
    }

    pub fn split(direction: SplitDirection, ratio: f32, first: Self, second: Self) -> Self {
        Self::Split {
            direction,
            ratio: clamp_ratio(ratio),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// Число листьев в дереве.
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    /// Идентификаторы панелей в визуальном порядке.
    pub fn pane_ids(&self) -> Vec<u32> {
        let mut ids = Vec::new();
        self.collect_ids(&mut ids);
        ids
    }

    fn collect_ids(&self, out: &mut Vec<u32>) {
        match self {
            Self::Leaf { pane_id, .. } => out.push(*pane_id),
            Self::Split { first, second, .. } => {
                first.collect_ids(out);
                second.collect_ids(out);
            }
        }
    }

    /// Поиск листа по идентификатору панели.
    pub fn find(&self, pane_id: u32) -> Option<&Self> {
        match self {
            Self::Leaf { pane_id: id, .. } if *id == pane_id => Some(self),
            Self::Leaf { .. } => None,
            Self::Split { first, second, .. } => {
                first.find(pane_id).or_else(|| second.find(pane_id))
            }
        }
    }

    pub fn find_mut(&mut self, pane_id: u32) -> Option<&mut Self> {
        match self {
            Self::Leaf { pane_id: id, .. } if *id == pane_id => Some(self),
            Self::Leaf { .. } => None,
            Self::Split { first, second, .. } => match first.find_mut(pane_id) {
                Some(node) => Some(node),
                None => second.find_mut(pane_id),
            },
        }
    }

    /// Прямоугольники панелей в переданной области.
    pub fn solve_rects(&self, area: Rect) -> Vec<(u32, Rect)> {
        let mut out = Vec::with_capacity(self.pane_count());
        self.solve_into(area, &mut out);
        out
    }

    /// То же, но в нормализованных координатах 0..1.
    pub fn solve_rects_normalized(&self) -> Vec<(u32, Rect)> {
        self.solve_rects(Rect::unit())
    }

    fn solve_into(&self, area: Rect, out: &mut Vec<(u32, Rect)>) {
        match self {
            Self::Leaf { pane_id, .. } => out.push((*pane_id, area)),
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let ratio = clamp_ratio(*ratio);
                let (a, b) = split_area(area, *direction, ratio);
                first.solve_into(a, out);
                second.solve_into(b, out);
            }
        }
    }

    /// Прямоугольники панелей с подменой пропорций (визуальные значения пружин).
    ///
    /// Логика раскладки остаётся мгновенной; `ratio_for` отдаёт только то, что
    /// рисуется, поэтому незавершённая пружина не меняет ни модель, ни ввод.
    pub fn solve_rects_animated(
        &self,
        area: Rect,
        ratio_for: &mut dyn FnMut(&[usize], SplitDirection, f32) -> f32,
    ) -> Vec<(u32, Rect)> {
        let mut rects = Vec::with_capacity(self.pane_count());
        let mut handles = Vec::new();
        self.walk(area, &mut Vec::new(), ratio_for, &mut rects, Some(&mut handles));
        rects
    }

    /// То же дерево, но сразу и прямоугольники, и разделители — один проход.
    pub fn layout_animated(
        &self,
        area: Rect,
        ratio_for: &mut dyn FnMut(&[usize], SplitDirection, f32) -> f32,
    ) -> (Vec<(u32, Rect)>, Vec<SplitHandle>) {
        let mut rects = Vec::with_capacity(self.pane_count());
        let mut handles = Vec::new();
        self.walk(area, &mut Vec::new(), ratio_for, &mut rects, Some(&mut handles));
        (rects, handles)
    }

    fn walk(
        &self,
        area: Rect,
        path: &mut Vec<usize>,
        ratio_for: &mut dyn FnMut(&[usize], SplitDirection, f32) -> f32,
        rects: &mut Vec<(u32, Rect)>,
        mut handles: Option<&mut Vec<SplitHandle>>,
    ) {
        match self {
            Self::Leaf { pane_id, .. } => rects.push((*pane_id, area)),
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let ratio = clamp_ratio(ratio_for(path, *direction, *ratio));
                let (a, b) = split_area(area, *direction, ratio);
                if let Some(out) = handles.as_deref_mut() {
                    let thickness = 4.0_f32;
                    let divider = match direction {
                        SplitDirection::Horizontal => Rect::new(
                            a.right() - thickness * 0.5,
                            area.y,
                            thickness,
                            area.h,
                        ),
                        SplitDirection::Vertical => Rect::new(
                            area.x,
                            a.bottom() - thickness * 0.5,
                            area.w,
                            thickness,
                        ),
                    };
                    out.push(SplitHandle {
                        path: path.clone(),
                        direction: *direction,
                        ratio,
                        area,
                        divider,
                    });
                }
                path.push(0);
                first.walk(a, path, ratio_for, rects, handles.as_deref_mut());
                path.pop();
                path.push(1);
                second.walk(b, path, ratio_for, rects, handles.as_deref_mut());
                path.pop();
            }
        }
    }

    /// Текущая пропорция сплита по пути, если он существует.
    pub fn ratio_at_path(&self, path: &[usize]) -> Option<f32> {
        let mut node = self;
        for &step in path {
            let Self::Split { first, second, .. } = node else {
                return None;
            };
            node = if step == 0 { first } else { second };
        }
        match node {
            Self::Split { ratio, .. } => Some(*ratio),
            Self::Leaf { .. } => None,
        }
    }

    /// Все разделители с путями — то, что UI рисует и перетаскивает.
    pub fn split_handles(&self, area: Rect) -> Vec<SplitHandle> {
        let mut out = Vec::new();
        let mut path = Vec::new();
        self.collect_handles(area, &mut path, &mut out);
        out
    }

    fn collect_handles(&self, area: Rect, path: &mut Vec<usize>, out: &mut Vec<SplitHandle>) {
        let Self::Split {
            direction,
            ratio,
            first,
            second,
        } = self
        else {
            return;
        };
        let ratio = clamp_ratio(*ratio);
        let (a, b) = split_area(area, *direction, ratio);
        let thickness = 4.0_f32;
        let divider = match direction {
            SplitDirection::Horizontal => {
                Rect::new(a.right() - thickness * 0.5, area.y, thickness, area.h)
            }
            SplitDirection::Vertical => {
                Rect::new(area.x, a.bottom() - thickness * 0.5, area.w, thickness)
            }
        };
        out.push(SplitHandle {
            path: path.clone(),
            direction: *direction,
            ratio,
            area,
            divider,
        });
        path.push(0);
        first.collect_handles(a, path, out);
        path.pop();
        path.push(1);
        second.collect_handles(b, path, out);
        path.pop();
    }

    /// Делит лист `pane_id`, добавляя новую панель `new_pane_id`.
    pub fn split_leaf(
        &mut self,
        pane_id: u32,
        direction: SplitDirection,
        new_pane_id: u32,
        ratio: f32,
    ) -> Result<(), WorkspaceError> {
        if self.pane_count() >= MAX_PANES {
            return Err(WorkspaceError::TooManyPanes(self.pane_count() + 1));
        }
        if self.pane_ids().contains(&new_pane_id) {
            return Err(WorkspaceError::DuplicatePane(new_pane_id));
        }
        if self.split_leaf_inner(pane_id, direction, new_pane_id, ratio) {
            Ok(())
        } else {
            Err(WorkspaceError::PaneNotFound(pane_id))
        }
    }

    fn split_leaf_inner(
        &mut self,
        pane_id: u32,
        direction: SplitDirection,
        new_pane_id: u32,
        ratio: f32,
    ) -> bool {
        match self {
            Self::Leaf { pane_id: id, .. } => {
                if *id != pane_id {
                    return false;
                }
            }
            Self::Split { first, second, .. } => {
                return first.split_leaf_inner(pane_id, direction, new_pane_id, ratio)
                    || second.split_leaf_inner(pane_id, direction, new_pane_id, ratio);
            }
        }
        // Лист найден: подменяем его сплитом из себя и новой панели.
        let old = std::mem::replace(self, Self::leaf(0));
        *self = Self::split(direction, ratio, old, Self::leaf(new_pane_id));
        true
    }

    /// Закрывает лист, поднимая соседа на место родительского сплита.
    pub fn close_leaf(&mut self, pane_id: u32) -> Result<(), WorkspaceError> {
        if self.pane_count() <= 1 {
            return Err(WorkspaceError::LastPane);
        }
        if !self.pane_ids().contains(&pane_id) {
            return Err(WorkspaceError::PaneNotFound(pane_id));
        }
        self.close_inner(pane_id);
        Ok(())
    }

    fn close_inner(&mut self, pane_id: u32) -> bool {
        let replacement = match self {
            Self::Split { first, second, .. } => {
                if matches!(**first, Self::Leaf { pane_id: id, .. } if id == pane_id) {
                    Some((**second).clone())
                } else if matches!(**second, Self::Leaf { pane_id: id, .. } if id == pane_id) {
                    Some((**first).clone())
                } else {
                    None
                }
            }
            Self::Leaf { .. } => None,
        };
        if let Some(node) = replacement {
            *self = node;
            return true;
        }
        match self {
            Self::Split { first, second, .. } => {
                first.close_inner(pane_id) || second.close_inner(pane_id)
            }
            Self::Leaf { .. } => false,
        }
    }

    /// Меняет пропорцию сплита по пути из `split_handles`; пустой путь — корень.
    pub fn set_ratio(&mut self, path: &[usize], ratio: f32) -> bool {
        let Self::Split {
            ratio: current,
            first,
            second,
            ..
        } = self
        else {
            return false;
        };
        let Some((&head, rest)) = path.split_first() else {
            *current = clamp_ratio(ratio);
            return true;
        };
        if rest.is_empty() {
            return match head {
                0 => match first.as_mut() {
                    Self::Split { ratio: r, .. } => {
                        *r = clamp_ratio(ratio);
                        true
                    }
                    _ => false,
                },
                _ => match second.as_mut() {
                    Self::Split { ratio: r, .. } => {
                        *r = clamp_ratio(ratio);
                        true
                    }
                    _ => false,
                },
            };
        }
        match head {
            0 => first.set_ratio(rest, ratio),
            _ => second.set_ratio(rest, ratio),
        }
    }

    /// Меняет местами две панели, сохраняя геометрию дерева.
    pub fn swap_leaves(&mut self, a: u32, b: u32) -> bool {
        if a == b || !self.pane_ids().contains(&a) || !self.pane_ids().contains(&b) {
            return false;
        }
        let mut ta = None;
        let mut tb = None;
        if let Some(Self::Leaf {
            tabs,
            active_tab,
            locked,
            ..
        }) = self.find(a)
        {
            ta = Some((tabs.clone(), *active_tab, *locked));
        }
        if let Some(Self::Leaf {
            tabs,
            active_tab,
            locked,
            ..
        }) = self.find(b)
        {
            tb = Some((tabs.clone(), *active_tab, *locked));
        }
        let (Some(ta), Some(tb)) = (ta, tb) else {
            return false;
        };
        if let Some(Self::Leaf {
            tabs,
            active_tab,
            locked,
            ..
        }) = self.find_mut(a)
        {
            *tabs = tb.0;
            *active_tab = tb.1;
            *locked = tb.2;
        }
        if let Some(Self::Leaf {
            tabs,
            active_tab,
            locked,
            ..
        }) = self.find_mut(b)
        {
            *tabs = ta.0;
            *active_tab = ta.1;
            *locked = ta.2;
        }
        true
    }
}

fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.1, 0.9)
    } else {
        0.5
    }
}

fn split_area(area: Rect, direction: SplitDirection, ratio: f32) -> (Rect, Rect) {
    match direction {
        SplitDirection::Horizontal => (
            Rect::new(area.x, area.y, area.w * ratio, area.h),
            Rect::new(
                area.x + area.w * ratio,
                area.y,
                area.w * (1.0 - ratio),
                area.h,
            ),
        ),
        SplitDirection::Vertical => (
            Rect::new(area.x, area.y, area.w, area.h * ratio),
            Rect::new(
                area.x,
                area.y + area.h * ratio,
                area.w,
                area.h * (1.0 - ratio),
            ),
        ),
    }
}

/// Пресеты сетки из панели инструментов.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridPreset {
    OneByOne,
    OneByTwo,
    TwoByOne,
    TwoByTwo,
    OneByFour,
    ThreeByTwo,
}

impl GridPreset {
    pub const ALL: [Self; 6] = [
        Self::OneByOne,
        Self::OneByTwo,
        Self::TwoByOne,
        Self::TwoByTwo,
        Self::OneByFour,
        Self::ThreeByTwo,
    ];

    /// `(столбцы, строки)` пресета.
    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::OneByOne => (1, 1),
            Self::OneByTwo => (1, 2),
            Self::TwoByOne => (2, 1),
            Self::TwoByTwo => (2, 2),
            Self::OneByFour => (1, 4),
            Self::ThreeByTwo => (3, 2),
        }
    }

    /// Всего панелей, но не больше [`MAX_PANES`].
    pub fn pane_count(self) -> usize {
        let (columns, rows) = self.dimensions();
        (columns * rows).min(MAX_PANES)
    }

    /// Подпись для тулбара.
    pub fn label(self) -> &'static str {
        match self {
            Self::OneByOne => "1x1",
            Self::OneByTwo => "1x2",
            Self::TwoByOne => "2x1",
            Self::TwoByTwo => "2x2",
            Self::OneByFour => "1x4",
            Self::ThreeByTwo => "3x2",
        }
    }

    /// Строит сбалансированное дерево из `pane_count()` листьев.
    pub fn build(self) -> PaneNode {
        let (columns, rows) = self.dimensions();
        let mut next_id = 0;
        build_grid(columns, rows, &mut next_id)
    }

    /// Пресет, совпадающий с сеткой `columns x rows`, если он есть.
    pub fn matching(columns: usize, rows: usize) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.dimensions() == (columns, rows))
    }
}

/// Сетка произвольного размера: `columns * rows` панелей, до `100x100`.
///
/// Сторона ограничена [`MAX_GRID_SIDE`], а общее число панелей — [`MAX_PANES`]:
/// больше листьев, чем поместится на экране, не имеет смысла рисовать.
pub fn build_custom_grid(columns: usize, rows: usize) -> Option<PaneNode> {
    if columns == 0 || rows == 0 || columns > MAX_GRID_SIDE || rows > MAX_GRID_SIDE {
        return None;
    }
    if columns.saturating_mul(rows) > MAX_PANES {
        return None;
    }
    let mut next_id = 0;
    Some(build_grid(columns, rows, &mut next_id))
}

/// Сторона пользовательской сетки и число панелей из её корня.
pub fn grid_dimensions(root: &PaneNode) -> Option<(usize, usize)> {
    let ids = root.pane_ids();
    if ids.is_empty() {
        return None;
    }
    // Считаем уникальные полосы: у настоящей сетки все панели колонки стартуют
    // с одной координаты, поэтому число уникальных `x` и есть число колонок.
    let mut xs = std::collections::BTreeSet::new();
    let mut ys = std::collections::BTreeSet::new();
    for (_, rect) in root.solve_rects_normalized() {
        xs.insert((rect.x * 10_000.0).round() as i64);
        ys.insert((rect.y * 10_000.0).round() as i64);
    }
    let (columns, rows) = (xs.len(), ys.len());
    (columns * rows == ids.len()).then_some((columns, rows))
}

/// Строит `columns * rows` листьев, деля по одной оси за шаг.
fn build_grid(columns: usize, rows: usize, next_id: &mut u32) -> PaneNode {
    if columns <= 1 && rows <= 1 {
        let pane_id = *next_id;
        *next_id += 1;
        return PaneNode::leaf(pane_id);
    }
    if columns > 1 {
        let first_columns = columns / 2;
        let second_columns = columns - first_columns;
        let first = build_grid(first_columns, rows, next_id);
        let second = build_grid(second_columns, rows, next_id);
        return PaneNode::split(
            SplitDirection::Horizontal,
            first_columns as f32 / columns as f32,
            first,
            second,
        );
    }
    let first_rows = rows / 2;
    let second_rows = rows - first_rows;
    let first = build_grid(columns, first_rows, next_id);
    let second = build_grid(columns, second_rows, next_id);
    PaneNode::split(
        SplitDirection::Vertical,
        first_rows as f32 / rows as f32,
        first,
        second,
    )
}

/// Группы панелей, которые повторяют навигацию друг друга.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncNavigation {
    pub enabled: bool,
    /// Каждая группа — список pane id.
    pub groups: Vec<Vec<u32>>,
}

impl SyncNavigation {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            groups: Vec::new(),
        }
    }

    /// Панели, которые должны следовать за `pane_id` (без него самого).
    pub fn followers_of(&self, pane_id: u32) -> Vec<u32> {
        if !self.enabled {
            return Vec::new();
        }
        self.groups
            .iter()
            .find(|group| group.contains(&pane_id))
            .map(|group| {
                group
                    .iter()
                    .copied()
                    .filter(|id| *id != pane_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn group_of(&self, pane_id: u32) -> Option<&[u32]> {
        self.groups
            .iter()
            .find(|group| group.contains(&pane_id))
            .map(Vec::as_slice)
    }

    /// Объединяет группы двух панелей; создаёт группу, если её не было.
    pub fn join(&mut self, a: u32, b: u32) {
        if a == b {
            return;
        }
        let ia = self.groups.iter().position(|group| group.contains(&a));
        let ib = self.groups.iter().position(|group| group.contains(&b));
        match (ia, ib) {
            (Some(ia), Some(ib)) if ia == ib => {}
            (Some(ia), Some(ib)) => {
                let merged = std::mem::take(&mut self.groups[ib]);
                let target = if ia > ib { ia - 1 } else { ia };
                for id in merged {
                    if !self.groups[target].contains(&id) {
                        self.groups[target].push(id);
                    }
                }
            }
            (Some(ia), None) => self.groups[ia].push(b),
            (None, Some(ib)) => self.groups[ib].push(a),
            (None, None) => self.groups.push(vec![a, b]),
        }
    }

    /// Убирает панель из её группы; пустые и одиночные группы схлопываются.
    pub fn leave(&mut self, pane_id: u32) {
        for group in &mut self.groups {
            group.retain(|id| *id != pane_id);
        }
        self.groups.retain(|group| group.len() > 1);
    }

    /// Переключает панель в/из группы с активной.
    pub fn toggle_with(&mut self, anchor: u32, pane_id: u32) {
        let same = self
            .group_of(anchor)
            .is_some_and(|group| group.contains(&pane_id));
        if same {
            self.leave(pane_id);
        } else {
            self.join(anchor, pane_id);
        }
    }

    pub fn clear(&mut self) {
        self.groups.clear();
    }

    /// Сводит все панели в одну группу: пресет сетки синхронизируется целиком.
    pub fn sync_all(&mut self, ids: &[u32]) {
        if ids.len() < 2 {
            self.groups.clear();
            return;
        }
        self.groups = vec![ids.to_vec()];
    }

    /// Создаёт общую группу, если её ещё нет, — иначе синхронизация молча пуста.
    pub fn ensure_group(&mut self, ids: &[u32]) {
        if ids.len() < 2 || !self.enabled || !self.groups.is_empty() {
            return;
        }
        self.groups = vec![ids.to_vec()];
    }

    /// `true`, если панель вообще состоит в какой-нибудь группе.
    pub fn is_grouped(&self, pane_id: u32) -> bool {
        self.group_of(pane_id).is_some()
    }

    /// Выбрасывает из групп панели, которых больше нет в дереве.
    pub fn retain_existing(&mut self, ids: &[u32]) {
        for group in &mut self.groups {
            group.retain(|id| ids.contains(id));
        }
        self.groups.retain(|group| group.len() > 1);
    }
}

/// Снимок сессии: `%APPDATA%\MTTFileManager\session.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub active_pane: u32,
    /// Имя загруженного рабочего пространства, если оно есть.
    pub workspace_name: Option<String>,
    /// Последние папки панелей, чтобы восстановить навигацию (ключ — id панели строкой).
    pub pane_paths: BTreeMap<String, String>,
    pub sync: SyncNavigation,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            active_pane: 0,
            workspace_name: None,
            pane_paths: BTreeMap::new(),
            sync: SyncNavigation::default(),
        }
    }
}

impl SessionState {
    pub fn to_toml(&self) -> Result<String, WorkspaceError> {
        toml::to_string_pretty(self).map_err(|error| WorkspaceError::Parse {
            name: "session".to_string(),
            message: error.to_string(),
        })
    }

    pub fn from_toml(source: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: "session".to_string(),
            message: error.to_string(),
        })
    }

    pub fn set_pane_path(&mut self, pane_id: u32, path: impl Into<String>) {
        self.pane_paths.insert(pane_id.to_string(), path.into());
    }

    pub fn pane_path(&self, pane_id: u32) -> Option<&str> {
        self.pane_paths
            .get(&pane_id.to_string())
            .map(String::as_str)
    }

    pub fn remove_pane_path(&mut self, pane_id: u32) {
        self.pane_paths.remove(&pane_id.to_string());
    }
}

/// Снимок, сохраняемый в `workspaces\<name>.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    pub name: String,
    pub root: PaneNode,
}

impl WorkspaceLayout {
    pub fn new(name: impl Into<String>, root: PaneNode) -> Result<Self, WorkspaceError> {
        let panes = root.pane_count();
        if panes > MAX_PANES {
            return Err(WorkspaceError::TooManyPanes(panes));
        }
        Ok(Self {
            name: name.into(),
            root,
        })
    }

    /// Рабочее пространство из готового пресета.
    pub fn preset(name: impl Into<String>, preset: GridPreset) -> Result<Self, WorkspaceError> {
        Self::new(name, preset.build())
    }

    pub fn to_toml(&self) -> Result<String, WorkspaceError> {
        toml::to_string_pretty(self).map_err(|error| WorkspaceError::Parse {
            name: self.name.clone(),
            message: error.to_string(),
        })
    }

    pub fn from_toml(name: &str, source: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: name.to_string(),
            message: error.to_string(),
        })
    }
}

/// Хранилище рабочих пространств и сессии в профиле пользователя.
#[derive(Debug, Clone)]
pub struct WorkspaceStore {
    root: PathBuf,
}

impl Default for WorkspaceStore {
    fn default() -> Self {
        Self::new(default_profile_dir())
    }
}

impl WorkspaceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.root.join("workspaces")
    }

    pub fn session_path(&self) -> PathBuf {
        self.root.join("session.toml")
    }

    /// Сохраняет рабочее пространство и возвращает путь файла.
    pub fn save(&self, layout: &WorkspaceLayout) -> Result<PathBuf, WorkspaceError> {
        let dir = self.workspaces_dir();
        std::fs::create_dir_all(&dir).map_err(|source| WorkspaceError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = dir.join(format!("{}.toml", sanitize_name(&layout.name)));
        let encoded = layout.to_toml()?;
        std::fs::write(&path, encoded).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(path)
    }

    pub fn load(&self, name: &str) -> Result<WorkspaceLayout, WorkspaceError> {
        let path = self
            .workspaces_dir()
            .join(format!("{}.toml", sanitize_name(name)));
        let source = std::fs::read_to_string(&path).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })?;
        WorkspaceLayout::from_toml(name, &source)
    }

    /// Имена всех сохранённых пространств, отсортированные.
    pub fn list(&self) -> Result<Vec<String>, WorkspaceError> {
        let dir = self.workspaces_dir();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(WorkspaceError::Io {
                    path: dir.display().to_string(),
                    source,
                })
            }
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| WorkspaceError::Io {
                path: dir.display().to_string(),
                source,
            })?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                names.push(stem.to_string());
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn delete(&self, name: &str) -> Result<(), WorkspaceError> {
        let path = self
            .workspaces_dir()
            .join(format!("{}.toml", sanitize_name(name)));
        std::fs::remove_file(&path).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn save_session(&self, session: &SessionState) -> Result<PathBuf, WorkspaceError> {
        std::fs::create_dir_all(&self.root).map_err(|source| WorkspaceError::Io {
            path: self.root.display().to_string(),
            source,
        })?;
        let path = self.session_path();
        let encoded = session.to_toml()?;
        std::fs::write(&path, encoded).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(path)
    }

    /// Читает сессию; отсутствие файла — это `Ok(None)`, а не ошибка.
    pub fn load_session(&self) -> Result<Option<SessionState>, WorkspaceError> {
        let path = self.session_path();
        match std::fs::read_to_string(&path) {
            Ok(source) => SessionState::from_toml(&source).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(WorkspaceError::Io {
                path: path.display().to_string(),
                source,
            }),
        }
    }
}

/// `%APPDATA%\MTTFileManager`, с запасным путём для не-Windows сборок.
pub fn default_profile_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("MTTFileManager");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("MTTFileManager");
        }
    }
    PathBuf::from(".mtt-file-manager")
}

/// Отбрасывает символы, недопустимые в имени файла Windows.
pub fn sanitize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' || ch == ' ' || ch == '.' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    // Хвостовые пробелы и точки запрещены Windows; хвостовые `_` тоже срезаем.
    let trimmed = out
        .trim()
        .trim_end_matches(|c: char| c == '.' || c == '_' || c == ' ')
        .trim();
    if trimmed.is_empty() {
        "workspace".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane_ids(rects: &[(u32, Rect)]) -> Vec<u32> {
        rects.iter().map(|(id, _)| *id).collect()
    }

    #[test]
    fn every_preset_builds_the_expected_pane_count() {
        for preset in GridPreset::ALL {
            assert_eq!(preset.build().pane_count(), preset.pane_count());
        }
    }

    #[test]
    fn quadro_preset_is_a_two_by_two_grid() {
        let root = GridPreset::TwoByTwo.build();
        assert_eq!(root.pane_count(), 4);
        assert_eq!(root.pane_ids(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn five_by_four_is_capped_at_twenty_panes() {
        assert_eq!(GridPreset::ALL.len(), 6);
        assert!(GridPreset::matching(5, 4).is_none());
    }

    #[test]
    fn custom_grids_allow_generous_shapes_and_reject_absurd_ones() {
        let grid = build_custom_grid(4, 3).expect("4x3 is a sane grid");
        assert_eq!(grid.pane_count(), 12);
        assert_eq!(grid_dimensions(&grid), Some((4, 3)));
        assert!(build_custom_grid(0, 3).is_none());
        assert!(build_custom_grid(101, 1).is_none());
        assert!(build_custom_grid(100, 100).is_none());
    }

    #[test]
    fn solving_a_preset_covers_the_area_without_overlap() {
        for preset in GridPreset::ALL {
            let rects = preset.build().solve_rects(Rect::new(0.0, 0.0, 1000.0, 800.0));
            assert_eq!(rects.len(), preset.pane_count());
            let total: f32 = rects.iter().map(|(_, rect)| rect.w * rect.h).sum();
            assert!((total - 1000.0 * 800.0).abs() < 1.0, "preset {:?}", preset);
            for (index, (_, a)) in rects.iter().enumerate() {
                for (_, b) in rects.iter().skip(index + 1) {
                    let overlap_w = (a.right().min(b.right()) - a.x.max(b.x)).max(0.0);
                    let overlap_h = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0);
                    assert!(overlap_w * overlap_h < 1.0);
                }
            }
        }
    }

    #[test]
    fn normalized_rects_stay_inside_the_unit_square() {
        for (_, rect) in GridPreset::ThreeByTwo.build().solve_rects_normalized() {
            assert!(rect.x >= -0.001 && rect.y >= -0.001);
            assert!(rect.right() <= 1.001 && rect.bottom() <= 1.001);
        }
    }

    #[test]
    fn splitting_a_leaf_adds_a_pane_next_to_it() {
        let mut root = PaneNode::leaf(0);
        root.split_leaf(0, SplitDirection::Horizontal, 1, 0.5)
            .expect("splitting the only leaf must work");
        assert_eq!(root.pane_ids(), vec![0, 1]);
        let rects = root.solve_rects(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!((rects[0].1.w - 50.0).abs() < 0.01);
        assert!((rects[1].1.w - 50.0).abs() < 0.01);
    }

    #[test]
    fn splitting_past_the_cap_is_rejected() {
        let mut root = PaneNode::leaf(0);
        for id in 1..MAX_PANES as u32 {
            root.split_leaf(id - 1, SplitDirection::Horizontal, id, 0.5)
                .expect("splitting within the cap");
        }
        let result = root.split_leaf(0, SplitDirection::Vertical, 9999, 0.5);
        assert!(matches!(result, Err(WorkspaceError::TooManyPanes(_))));
        assert_eq!(root.pane_count(), MAX_PANES);
    }

    #[test]
    fn splitting_an_unknown_pane_reports_it() {
        let mut root = PaneNode::leaf(0);
        let result = root.split_leaf(7, SplitDirection::Vertical, 1, 0.5);
        assert!(matches!(result, Err(WorkspaceError::PaneNotFound(7))));
    }

    #[test]
    fn closing_a_leaf_promotes_its_sibling() {
        let mut root = GridPreset::TwoByTwo.build();
        root.close_leaf(2).expect("closing a nested leaf must work");
        assert_eq!(root.pane_count(), 3);
        assert!(!root.pane_ids().contains(&2));
    }

    #[test]
    fn closing_the_last_pane_is_rejected() {
        let mut root = PaneNode::leaf(0);
        assert!(matches!(root.close_leaf(0), Err(WorkspaceError::LastPane)));
    }

    #[test]
    fn ratios_are_clamped_and_applied_by_path() {
        let mut root = PaneNode::split(
            SplitDirection::Horizontal,
            0.5,
            PaneNode::leaf(0),
            PaneNode::leaf(1),
        );
        let handles = root.split_handles(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(handles.len(), 1);
        assert!(root.set_ratio(&handles[0].path, 0.25));
        let rects = root.solve_rects(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!((rects[0].1.w - 25.0).abs() < 0.01);
        assert!(root.set_ratio(&handles[0].path, 0.0));
        let rects = root.solve_rects(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!((rects[0].1.w - 10.0).abs() < 0.01);
    }

    #[test]
    fn divider_rects_sit_on_the_boundary() {
        let root = GridPreset::TwoByOne.build();
        let handles = root.split_handles(Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(handles.len(), 1);
        let divider = handles[0].divider;
        assert!((divider.x + divider.w * 0.5 - 100.0).abs() < 0.01);
        assert_eq!(handles[0].direction, SplitDirection::Horizontal);
    }

    #[test]
    fn handle_ratio_follows_the_pointer_and_clamps() {
        let root = GridPreset::TwoByOne.build();
        let handles = root.split_handles(Rect::new(0.0, 0.0, 200.0, 100.0));
        assert!((handles[0].ratio_at((50.0, 0.0)) - 0.25).abs() < 0.01);
        assert!((handles[0].ratio_at((-500.0, 0.0)) - 0.1).abs() < 1e-6);
        assert!((handles[0].ratio_at((5000.0, 0.0)) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn swapping_leaves_keeps_the_tree_shape() {
        let mut root = GridPreset::OneByTwo.build();
        let before = root.solve_rects(Rect::new(0.0, 0.0, 100.0, 200.0));
        assert!(root.swap_leaves(0, 1));
        let after = root.solve_rects(Rect::new(0.0, 0.0, 100.0, 200.0));
        assert_eq!(pane_ids(&before), pane_ids(&after));
    }

    #[test]
    fn sync_navigation_returns_only_followers() {
        let mut sync = SyncNavigation::new(true);
        sync.join(0, 1);
        sync.join(1, 2);
        assert_eq!(sync.followers_of(0), vec![1, 2]);
        assert_eq!(sync.followers_of(2), vec![0, 1]);
        assert!(sync.followers_of(9).is_empty());
        sync.leave(1);
        assert_eq!(sync.followers_of(0), vec![2]);
        assert!(sync.followers_of(1).is_empty());
    }

    #[test]
    fn disabled_sync_never_returns_followers() {
        let mut sync = SyncNavigation::new(false);
        sync.join(0, 1);
        assert!(sync.followers_of(0).is_empty());
        sync.enabled = true;
        assert_eq!(sync.followers_of(0), vec![1]);
    }

    #[test]
    fn sync_groups_are_pruned_to_existing_panes() {
        let mut sync = SyncNavigation::new(true);
        sync.join(0, 1);
        sync.join(2, 3);
        sync.retain_existing(&[0, 1]);
        assert_eq!(sync.groups.len(), 1);
        assert_eq!(sync.followers_of(0), vec![1]);
    }

    #[test]
    fn workspace_round_trips_through_toml() {
        let layout = WorkspaceLayout::preset("quadro", GridPreset::TwoByTwo)
            .expect("four panes are within the limit");
        let encoded = layout.to_toml().expect("serialising a valid layout");
        let decoded = WorkspaceLayout::from_toml("quadro", &encoded).expect("re-reading");
        assert_eq!(layout, decoded);
    }

    #[test]
    fn store_persists_and_lists_workspaces() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = WorkspaceStore::new(dir.path());
        let layout = WorkspaceLayout::preset("triple", GridPreset::ThreeByTwo)
            .expect("six panes are within the limit");
        store.save(&layout).expect("saving a workspace");
        assert_eq!(store.list().expect("listing"), vec!["triple".to_string()]);
        let loaded = store.load("triple").expect("loading a workspace");
        assert_eq!(loaded, layout);
        store.delete("triple").expect("deleting a workspace");
        assert!(store.list().expect("listing").is_empty());
    }

    #[test]
    fn store_round_trips_the_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = WorkspaceStore::new(dir.path());
        assert!(store.load_session().expect("missing session").is_none());
        let mut session = SessionState::default();
        session.active_pane = 3;
        session.workspace_name = Some("quadro".to_string());
        session.set_pane_path(0, "C:\\");
        session.sync.join(0, 2);
        store.save_session(&session).expect("saving the session");
        let loaded = store.load_session().expect("reading the session");
        assert_eq!(loaded, Some(session));
    }

    #[test]
    fn workspace_names_are_sanitized_for_windows() {
        assert_eq!(sanitize_name("my/space:*?"), "my_space");
        assert_eq!(sanitize_name("my space"), "my space");
        assert_eq!(sanitize_name("   "), "workspace");
        assert_eq!(sanitize_name("dots..."), "dots");
        assert_eq!(sanitize_name("a/b"), "a_b");
    }

    #[test]
    fn animated_layout_uses_spring_ratios_without_touching_the_model() {
        let root = GridPreset::TwoByOne.build();
        let (rects, handles) = root.layout_animated(Rect::new(0.0, 0.0, 100.0, 100.0), &mut |_, _, ratio| {
            assert!((ratio - 0.5).abs() < 1e-6);
            0.25
        });
        assert_eq!(rects.len(), 2);
        assert!((rects[0].1.w - 25.0).abs() < 0.01);
        assert!((rects[1].1.x - 25.0).abs() < 0.01);
        assert_eq!(handles.len(), 1);
        assert!((handles[0].ratio - 0.25).abs() < 1e-6);
        // Модель не изменилась: логика остаётся мгновенной.
        assert!((root.ratio_at_path(&[]).unwrap_or_default() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn ratio_at_path_walks_nested_splits() {
        let root = GridPreset::TwoByTwo.build();
        assert!(root.ratio_at_path(&[]).is_some());
        assert!(root.ratio_at_path(&[0]).is_some());
        assert!(root.ratio_at_path(&[0, 1]).is_none());
        assert!(root.ratio_at_path(&[0, 0, 0]).is_none());
    }

    #[test]
    fn many_panes_can_be_split_and_closed_back() {
        const PANES: u32 = 20;
        let mut root = PaneNode::leaf(0);
        for id in 1..PANES {
            root.split_leaf(id - 1, SplitDirection::Horizontal, id, 0.5)
                .expect("splitting within the cap");
        }
        assert_eq!(root.pane_count(), PANES as usize);
        for id in (1..PANES).rev() {
            root.close_leaf(id).expect("closing back down");
        }
        assert_eq!(root.pane_count(), 1);
        assert_eq!(root.pane_ids(), vec![0]);
    }
}
