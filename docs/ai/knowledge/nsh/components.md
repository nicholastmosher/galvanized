# NSH Base Components Overview

This document provides an overview of all available base components in the nsh-base crate that can be used when building applications.

## Primitives (nsh_core::prelude)

These are the fundamental building blocks that all UI elements are built from:

| Element | Description |
|---------|-------------|
| `view()` | The core primitive for creating layout containers |
| `text(content)` | Displays text content |
| `image(src)` | Shows images |
| `scroll()` | Scrollable container |
| `list(count, |at| row)` | Virtualized list with recycling |
| `canvas(painter)` | Custom 2D drawing canvas |
| `shader(program)` | GPU-accelerated rendering with WGSL shaders |
| `web_view(url)` | Web content display |
| `video(url)` | Video playback |
| `overlay()` | Overlay positioning system |
| `when(condition, builder)` | Conditional element rendering |
| `each(items, builder)` | Repeating element rendering |

## Base Components (nsh_base)

These are the reusable components that own behavior, state, focus and accessibility:

| Component | Purpose | When to Use |
|-----------|---------|-------------|
| `AlertDialog` | System alert and action sheet | For displaying important messages or actions that require user confirmation |
| `Accordion` | Stacked sections that expand/collapse | For organizing content in collapsible sections |
| `Avatar`, `AvatarGroup` | User profile images with fallbacks | When displaying user information or avatars |
| `Button` | Pressable control with states and roles | Any interactive element that should respond to presses |
| `Carousel` | Slides shown one at a time | For image galleries or step-by-step content presentation |
| `Checkbox` | Checked/unchecked/indeterminate control | When users need to select multiple options or indicate state |
| `Collapsible` | Expand/collapse regions | For hiding/showing content sections |
| `Command` | Command palette for keyboard shortcuts | For complex apps with many commands and keyboard navigation |
| `DataTable` | Tabular data display with sorting and selection | For displaying large datasets in tabular form |
| `Dialog` | Modal overlays | For important interactions or forms that need to interrupt the user flow |
| `DiffView` | Text diff visualization | When comparing changes between texts |
| `DockArea` | Workspace layout with splits, tabs and docks | For complex layouts with resizable panels |
| `Editor` | Code editor with highlighting | For code editing functionality |
| `HoverCard` | Preview on hover | For providing contextual information when hovering over elements |
| `Input` | Native text input field | For user text entry |
| `Link` | Navigation control | When creating navigational elements that open pages or routes |
| `Menu`, `ContextMenu`, `MenuItem` | Menu systems with cascading submenus | For context menus and application menus |
| `NavStack`, `NavPage` | Native navigation stack | For page-based navigation flows |
| `NumberInput` | Numeric input with step controls | When users need to enter numbers with specific validation |
| `OtpInput` | One-time password entry | For authentication systems requiring 6-digit codes |
| `Pagination` | Page navigation controls | For navigating through large datasets or content |
| `Plot` | Charting components | For data visualization and charts |
| `Popover` | Popup content anchored to triggers | For tooltips, dropdowns, or contextual menus |
| `Progress` | Progress indicators | When showing task completion status |
| `Radio`, `RadioGroup` | Single selection from multiple options | When users need to choose one option from a set |
| `ResizablePanelGroup`, `ResizablePanel` | Resizable panels with handles | For flexible layouts with user-adjustable panels |
| `Scrollbar` | Custom scrollbars | When needing custom scrollbar styling |
| `Select` | Dropdown selector with search | For selecting options from a list with search capability |
| `Sheet` | Edge panel overlays | For mobile-friendly bottom sheets or side panels |
| `Slider` | Range input control | For numeric input with visual feedback |
| `SplitView` | Navigation stack layouts | For responsive layouts that adapt between desktop and mobile |
| `Switch` | On/off toggle control | For binary state toggling |
| `Table` | Tabular data display | For structured tabular data |
| `Tab`, `Tabs` | Tabbed interface controls | When organizing content into tabs |
| `TextView` | Markdown/HTML document viewer | For displaying formatted text content |
| `Toast`, `ToastStack` | Notification system | For showing temporary status messages |
| `TitleBar` | Custom window title bar | When implementing custom window decorations |
| `Toggle`, `ToggleGroup` | Toggle buttons in toolbars | For toolbar items that can be toggled on/off |
| `Toolbar`, `ToolbarGroup`, `ToolbarSeparator` | Toolbar system | For organizing groups of controls |
| `Tooltip` | Hover hints | For providing additional context information |

## Component Usage Guidelines

### When to Use Each Component

- **Button**: Use for any interactive element that requires a press action
- **Input/Text Input**: Use for user text entry - prefer the more specific components when available
- **Checkbox**: For multiple selection or indicating partial states
- **Switch**: For binary on/off toggles
- **Select/ComboBox**: When users need to choose from a list of options
- **Dialog/Sheet**: For important actions that require confirmation or interrupt user flow
- **Tooltip/HoverCard**: For providing context without taking up space
- **Tabs/Accordion**: For organizing content into collapsible sections
- **Table/DataTable**: For displaying structured data
- **Slider/NumberInput**: When users need to select numeric values with visual feedback
- **Progress**: For indicating ongoing operations or completion status

### Component Architecture Notes

All base components in nsh-base:
- Own their behavior, state, focus and accessibility 
- Leave styling to the application (no built-in colors or styles)
- Take their look from app's styling using Tailwind classes or inline styles
- Implement proper accessibility roles and states
- Follow platform conventions for native interactions

The component system is designed to be composable - most components can be combined in various layouts while maintaining their individual behaviors.