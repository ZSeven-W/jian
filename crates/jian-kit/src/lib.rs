//! `jian-kit` — 25 core GPUI/`gpui-component`-style pure-Rust UI components
//! plus 11 atomic primitives and a direct `Painter` bridge built on
//! [`jian_ui`], [`jian_a11y`], and [`jian_text`] (spec §5.1).
//!
//! # Theme & Density
//! - [`Theme`] (`Light`, `Dark`, `HighContrastLight`, `HighContrastDark`) with WCAG AAA
//!   (`>= 7:1`) contrast palettes and `2px` focus rings.
//! - [`Density`] (`Compact`, `Default`, `Touch` with `>= 44px` hit targets and `22px`
//!   canvas selection handle radius).
//!
//! # All 25 Core Components
//! 1. [`Button`]  2. [`IconButton`]  3. [`Input`]  4. [`TextArea`]  5. [`ScrubInput`]
//! 6. [`ColorPicker`]  7. [`Select`]  8. [`Combobox`]  9. [`Popover`]
//! 10. [`DropdownMenu`]  11. [`ContextMenu`]  12. [`Dialog`]  13. [`Sheet`]
//! 14. [`Tooltip`]  15. [`Toast`] / [`ToastStack`]  16. [`Tabs`]  17. [`Accordion`]
//! 18. [`SplitPane`]  19. [`DockArea`]  20. [`VirtualList`]  21. [`VirtualTree`]
//! 22. [`ScrollArea`]  23. [`Markdown`]  24. [`CanvasSurface`]  25. [`TimelineView`]
//!
//! # Additional Atomic Primitives & Painter Bridge
//! - [`Switch`], [`Checkbox`], [`RadioGroup`], [`Slider`], [`Stepper`], [`SegmentedControl`],
//!   [`Badge`], [`Toolbar`], [`StatusBar`], [`Avatar`], [`Progress`], [`Separator`]
//! - [`paint_element_into`], [`paint_element_with_app`], [`paint_view_into`]

pub mod canvas_and_timeline;
pub mod controls;
pub mod error;
pub mod extra_chrome;
pub mod extra_controls;
pub mod markdown;
pub mod menus;
pub mod navigation;
pub mod overlays;
pub mod paint_bridge;
pub mod pickers;
mod segmented_control;
pub mod stepper;
pub mod text_inputs;
pub mod theme;
#[cfg(feature = "design-tokens")]
pub mod tokens;
pub mod virtualized;

pub use canvas_and_timeline::{
    CanvasSurface, CanvasSurfaceState, Keyframe, TimelineState, TimelineTrack, TimelineView,
};
pub use controls::{Button, ButtonSize, ButtonVariant, IconButton};
pub use error::{KitError, KitResult};
pub use extra_chrome::{
    AccessoryPlacement, AdaptiveAccessoryShell, Avatar, Badge, BadgeVariant, Progress,
    SafeAreaView, Separator, SeparatorOrientation, StatusBar, Toolbar,
};
pub use extra_controls::{
    Checkbox, RadioGroup, RadioOption, SegmentItem, SegmentedControl, Slider, SliderState, Switch,
};
pub use markdown::{parse_inline_spans, parse_markdown, InlineSpan, Markdown, MarkdownBlock};
pub use navigation::{
    Accordion, AccordionSection, AccordionState, DockArea, DockAreaState, DockGroup, DockPanel,
    SplitAxis, SplitPane, SplitPaneState, TabItem, Tabs, TabsState,
};
pub use overlays::{
    ContextMenu, Dialog, DropdownMenu, MenuItem, MenuState, Popover, Sheet, SheetSide, Toast,
    ToastKind, ToastStack, ToastStackState, Tooltip,
};
pub use paint_bridge::{
    paint_element_into, paint_element_with_app, paint_view_into, PaintBridgeOutput,
};
pub use pickers::{ColorPicker, ColorPickerState, Combobox, Select, SelectOption, SelectState};
pub use stepper::Stepper;
pub use text_inputs::{Input, InputState, ScrubInput, ScrubInputState, TextArea, TextAreaState};
pub use theme::{
    Density, Theme, ThemeMode, DESKTOP_HANDLE_RADIUS_PX, TOUCH_HANDLE_RADIUS_PX,
    TOUCH_MIN_HIT_TARGET_PX,
};
pub use virtualized::{
    FlatTreeRow, ScrollArea, ScrollAreaState, TreeNode, VScroll, VirtualList, VirtualListState,
    VirtualTree, VirtualTreeState,
};

/// Convenient glob-import prelude for applications using `jian-kit`.
pub mod prelude {
    pub use crate::{
        paint_element_into, paint_element_with_app, paint_view_into, AccessoryPlacement, Accordion,
        AccordionSection, AccordionState, AdaptiveAccessoryShell, Avatar, Badge, BadgeVariant,
        Button, ButtonSize, ButtonVariant, CanvasSurface, CanvasSurfaceState, Checkbox,
        ColorPicker, ColorPickerState, Combobox, ContextMenu, Density, Dialog, DockArea,
        DockAreaState, DockGroup, DockPanel, DropdownMenu, IconButton, Input, InputState, Keyframe,
        Markdown, MenuItem, MenuState, PaintBridgeOutput, Popover, Progress, RadioGroup,
        RadioOption, SafeAreaView, ScrollArea, ScrollAreaState, ScrubInput, ScrubInputState,
        SegmentItem, SegmentedControl, Select, SelectOption, SelectState, Separator,
        SeparatorOrientation, Sheet, SheetSide, Slider, SliderState, SplitAxis, SplitPane,
        SplitPaneState, StatusBar, Stepper, Switch, TabItem, Tabs, TabsState, TextArea,
        TextAreaState, Theme, ThemeMode, TimelineState, TimelineTrack, TimelineView, Toast,
        ToastKind, ToastStack, ToastStackState, Toolbar, Tooltip, TreeNode, VScroll, VirtualList,
        VirtualListState, VirtualTree, VirtualTreeState,
    };
}
