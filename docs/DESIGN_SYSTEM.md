# QryBase by PixelHaven — Design System & TablePlus 1:1 UI/UX Spec

- **Brand:** QryBase *(an open-source product by **PixelHaven** · `qrybase.dev`)*
- **Primary Slogan:** **"Query at native speed. Own the base."**
- **Reference Mockups:** `../brand/mockups/`

---

## 1. Visual Identity & Anti-Blue-Grey Color Contract

> **STRICT DESIGN RULE:** Zero blue-grey, zero navy-slate, zero Tailwind `#0B0F17`/`#1E293B` tints anywhere in the UI. Every dark and light surface MUST be **pure neutral `R = G = B` grayscale**, matching native macOS Dark/Light Mode and TablePlus's exact visual density.

![QryBase Brand Identity Sheet](../brand/mockups/brand-identity-sheet.jpg)

### 1.1 App Icon Master (Locked at M0: Concept B)

| Concept A (`> ≡` Chevron & Stacked Rows — Archive) | Concept B (Isometric Stacked `Q` & Query Beam — **Selected Master**) |
| :---: | :---: |
| ![Concept A](../brand/mockups/icon-concept-a-chevron.jpg) | ![Concept B](../brand/mockups/icon-concept-b-isometric-q.jpg) |

**Selected Master:** **Concept B** — pure anodized carbon (`#1A1A1A`) + brushed silver-white rim (`#F4F4F5`) + 3 stacked dark metallic isometric rounded-square tiers forming a `Q` pierced by a glowing **QryBase Emerald (`#22C55E`)** query beam, completely free of blue-grey haze. Master vectors and generated platform bundles live in `brand/icons/` (with a simplified flat monochrome glyph for `16px` / menu-bar / tray contexts).

### 1.2 Canonical Cross-Platform Design Tokens

```css
:root {
  /* Pure Neutral Dark Mode (R = G = B) */
  --qb-dark-rail:         #191919; /* Far-left vertical DB rail & bottom status footers */
  --qb-dark-toolbar:      #1D1D1D; /* Top single-row workspace toolbar */
  --qb-dark-canvas:       #1E1E1E; /* Main data grid & SQL editor background */
  --qb-dark-panel:        #222222; /* Left/right sidebars, popovers & modals */
  --qb-dark-zebra:        #232323; /* Alternating grid row fill */
  --qb-dark-hover:        #2A2A2A; /* Subtle row/button hover */
  --qb-dark-border:       #333333; /* 1px crisp neutral hairline divider */
  --qb-dark-text:         #E5E5E5; /* Primary UI & grid ink */
  --qb-dark-muted:        #8E8E8E; /* Secondary labels, SQL types, metadata (pure neutral R=G=B) */
  --qb-dark-null:         #555555; /* Muted NULL / EMPTY cell placeholders */

  /* Pure Neutral Light Mode (R = G = B) */
  --qb-light-rail:        #EBEBEB;
  --qb-light-toolbar:     #F2F2F2;
  --qb-light-canvas:      #FFFFFF;
  --qb-light-panel:       #F5F5F5;
  --qb-light-zebra:       #F9F9F9;
  --qb-light-border:      #DCDCDC;
  --qb-light-text:        #1A1A1A;
  --qb-light-muted:       #737373;
  --qb-light-null:        #A3A3A3;

  /* QryBase Brand Accent (Default / Non-Environment UI) */
  --qb-brand-emerald:     #22C55E; /* Brand mark, Local env, Safe/Connected state */
  --qb-brand-emerald-lt:  #16A34A; /* Light-mode accessible emerald */

  /* Dynamic Environment Chrome (Drives Banner, Active Table Pill, Active Data Tab, Modal CTA) */
  --qb-env-prod-banner:   #7A0909;
  --qb-env-prod-border:   #B91C1C;
  --qb-env-prod-accent:   #E5484D;

  --qb-env-stg-banner:    #78350F;
  --qb-env-stg-border:    #B45309;
  --qb-env-stg-accent:    #D97706;

  --qb-env-local-banner:  #134E2A;
  --qb-env-local-border:  #22C55E;
  --qb-env-local-accent:  #22C55E;

  /* Staged Grid Diff Overlays (Never Auto-Commit) */
  --qb-diff-edit-bg:      rgba(217, 119, 6, 0.24);  /* Modified cell (Amber) */
  --qb-diff-delete-bg:    rgba(229, 72, 77, 0.24);  /* Row marked for delete (Crimson) */
  --qb-diff-insert-bg:    rgba(34, 197, 94, 0.22);  /* Newly inserted row (Emerald) */
}
```

### 1.3 Typography

- **UI Chrome:** Native OS system font (`SF Pro` on Apple, `Adwaita Sans` / `Inter` on Linux, `Segoe UI Variable` on Windows), `12px–13px` dense desktop scale.
- **Data Grid, SQL Editor & Sidebar Types:** `SF Mono` / `JetBrains Mono` at `12px`, `font-variant-numeric: tabular-nums` (`tnum`) enabled everywhere so numbers, timestamps, and UUIDs align rigidly column-to-column.

---

## 2. Exact TablePlus 1:1 Screen Specifications

### 2.1 Welcome / Connection Manager Window (`⌘N`)

![Welcome Connection Manager](../brand/mockups/ui-welcome-connection-manager.jpg)

- **Geometry:** Compact 2-column split (~`680 × 480 pt`), non-bloated native list—no oversized marketing cards.
- **Left Pane (~36% width, `#1E1E1E`):**
  - Top-left macOS close button; centered QryBase icon; bold `QryBase` title; `Version X.Y.Z · by PixelHaven`.
  - Active server line (`QryBase Cloud (api.qrybase.dev)` or custom self-hosted host) + compact two-button row: `[ Account ]` `[ Self-Host ]`.
  - Subtle emerald status line (`Open Source · Up to date`).
  - Bottom three stacked full-width outlined buttons (`1px solid #333333`): `Backup Database`, `Restore Database`, `Create Connection` (plus menu/dropdown for `Import from TablePlus…`).
- **Right Pane (~64% width, `#1A1A1A`):**
  - Top bar: `+` button + full-width rounded `Search for connection...` input.
  - Collapsible environment/folder groups (`⌄ ⚠️ PRODUCTION`, `⌄ ● STAGING`, `⌄ ● LOCAL`).
  - Compact 2-line rows: circular 2-letter engine badge (`Pg`, `My`, `Ch`, `Sq`, `Rd`, `Mg`, `Ms`) + bold connection name + inline colored env tag `(production)` + muted monospace host/SSH subtitle (`10.0.4.12 : postgres` or `SSH : bastion-prod`).

---

### 2.2 Main Workspace — 5-Zone Data Grid View

![Data Grid View — PRODUCTION Chrome](../brand/mockups/ui-data-grid-prod.jpg)

Every desktop window uses the exact **5-zone TablePlus spatial layout**:

1. **Top Single-Row Toolbar (`40px` height, `#1D1D1D`, `1px solid #333333` bottom border):**
   - **Far-Left Cluster 1:** Sidebar Toggle (`◫`), Safe Mode / Connection Settings (`⛭`).
   - **Left Cluster 2 (Staged Actions):** Discard (`⊗`), Preview SQL (`👁`), Commit (`≣✓` — lights up with count badge when pending changes exist).
   - **Left Cluster 3 (Navigation):** Switch Connection (`🔌`), Open Database (`🛢️` = `⌘K`), New SQL Editor (`SQL` = `⌘E`).
   - **Center Wide Solid Environment Banner (`~55%` width):** Full-width solid rounded pill dynamically colored by environment (`PRODUCTION` = `#7A0909` + `#B91C1C` border) carrying crisp white monospace text:  
     `ENV | Engine Version : TLS : Connection : database : active_tab`
   - **Far-Right Utility Cluster:** Safe Mode Alert (`ⓘ`), Refresh (`↻`), Query Insights / Metrics (`📊`), Open Anything (`⌘` = `⌘P`), Bottom Console Toggle (`⬓`), Right Inspector Toggle (`◫` = `Space`).

2. **Far-Left Slim Vertical Database Rail (`46px` width, `#191919`):**
   - Vertically stacked database cylinder icons colored in the active environment hue (`defaultdb`, `billing`) with tiny centered labels beneath for instant 1-click database switching.
   - Tiny filter/settings icon anchored at bottom.

3. **Left Object Sidebar (`215px` default width, resizable, `#222222`, toggle `⌘0`):**
   - Top 3-tab segmented header: **`Items` | `Queries` | `History`** (active tab = raised `#333333` pill).
   - Search row: rounded `Search for item...` input + filter/sort sliders icon (`⫶`).
   - Collapsible tree: `> Functions`, `⌄ Tables`, `⌄ Views`.
   - **Signature Inline Column Expansion:** Every table row has a `>` disclosure triangle that expands **inline** to display every column name (with golden PK key icon on primary keys) and right-aligned muted SQL type (`bigint unsigned`, `varchar(255)`).
   - **Active Table Pill:** Full-width rounded pill highlighted in the connection's environment accent color (`#E5484D` in Production, `#D97706` in Staging, `#22C55E` in Local).
   - **Right-Click Table Context Menu (Exact TablePlus Order):**  
     `Open in new tab` · `Open structure` · `---` · `Item overview` · `Show Diagram` · `---` · `Copy name` · `Pin to top` · `---` · `Export >` · `Import >` · `---` · `New >` · `Copy Script As >` · `---` · `Clone...` · `Truncate... (⌥⌫)` · `Delete... (⌘⌫)`.
   - Bottom-left footer: `+ ⌄` button to create new Table / View / Function.

4. **Center Canvas (`#1E1E1E`):**
   - **Tab Bar (`30px`):** `< >` navigation arrows on left; wide centered dark pill tabs; split-pane toggle (`◫`) on right.
   - **Collapsible Filter Bar (toggled via `Filters`):** Horizontal bar directly above grid with modular rule chips (`[ column ▾ ] [ operator ▾ ] [ value ] [ + ] [ Apply ]`) + Raw `WHERE` switch.
   - **Data Grid:** Ultra-dense `24px` row height, pure neutral alternating zebra rows (`#1E1E1E` / `#232323`), crisp 1px vertical column lines, row index gutter (`#`), muted `#555555` `NULL` cells, inline FK jump arrows (`→`), inline staged diff colors (amber modified cell, crimson delete row, emerald new row). Empty zebra lines extend cleanly to fill remaining height.
   - **Exact Bottom Footer Bar (`32px`, `#191919`):**
     - Left: **`[ Data ]`** (solid env-colored pill when active) · `Structure` · `Index` · `[ + Row ]`
     - Center: `1–6 of 6 rows` (or `N pending changes · ⌘S to commit` when dirty)
     - Right: `[ 🔍 Filters ]` · `[ Columns ]` · `< ≣ >` pagination stepper

5. **Right Inspector Sidebar (`205px` default width, resizable, `#222222`, toggle `Space`):**
   - Top 2-tab segmented header: **`Details` | `Assistant`** (`Details` = Table stats / Row column editor; `Assistant` = Built-in BYOK AI assistant scoped to active session).
   - Search row: `Search for field...` + sliders icon.
   - Stacked vertical `#1E1E1E` field inputs (`data_size`, `index_size`, `total_size`, `comment` when no row selected; editable row columns + formatted JSON/Markdown/Hex viewers when a row is focused).

---

### 2.3 SQL Query Editor View (`⌘E`)

![SQL Query Editor — LOCAL Emerald Chrome](../brand/mockups/ui-sql-editor-local.jpg)

- Opens inside the exact same 5-zone shell with centered tab pill `SQL Query` (or saved filename).
- **Top Pane:** Pure `#1E1E1E` monospace SQL editor with subtle line numbers, syntax highlighting, schema-aware autocomplete, multi-cursor, and optional Vim mode.
- **Exact TablePlus Middle Action Divider (`30px`, `#1D1D1D`, `1px solid #303030` top/bottom):**
  - Left: sliders icon + muted monospace cursor info `line 6, column 24, location 178`.
  - Right: three compact neutral-dark dropdown buttons: **`[ No limit ⌄ ]`**, **`[ Beautify ⌘I ⌄ ]`**, **`[ Run Current ⌘↩ ⌄ ]`**.
- **Bottom Pane:** Pure neutral zebra-striped result grid (multi-statement queries create sub-tabs).

---

### 2.4 Essential Modals & Secondary Views

- **Open Database Modal (`⌘K`):** Centered floating `#222222` dialog (`1px solid #3A3A3A`), title `Open database`, rounded `Search for database...` input with environment-colored focus ring, database icon list, footer `[ Cancel ]` on left and `[ New... ] [ Open ]` (env-colored primary CTA) on right.
- **Open Anything (`⌘P`):** Floating Spotlight fuzzy-finder jumping across databases, schemas, tables, views, functions, saved queries, Compare & Sync, Data Rewind, Query Insights, and ER Diagrams.
- **Structure & Index Views (`⌃⌘]`):** Column definition grid (`Name`, `Type`, `Nullable`, `Default`, `Key`, `Extra`, `Comment`) + `Index` + `Foreign Keys` + `DDL Preview`, sharing the exact same non-auto-committing `⌘S` staged diff workflow.
- **Mobile Shells (iOS / iPadOS):** iPadOS mirrors the collapsible sidebar + `[ Data | Structure ]` footer natively in SwiftUI; iOS uses a compact navigation stack with environment-striped connection rows, swipeable grid/card data views, row detail sheets, and a custom SQL keyboard accessory bar.

---

## 3. Default TablePlus Keymap & Migration Rules

The **TablePlus** keymap ships as the default preset across macOS, Linux, and Windows (with optional Sequel Ace, DBeaver, and DataGrip presets selectable in Settings):

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Open Anything | `⌘ P` | `Ctrl + P` |
| Open Database | `⌘ K` | `Ctrl + K` |
| Switch Connection | `⇧ ⌘ K` | `Ctrl + Shift + K` |
| New SQL Query Tab | `⌘ E` | `Ctrl + E` |
| Run Current Query / Selection | `⌘ ↩` | `Ctrl + Enter` |
| Run All Statements | `⇧ ⌘ ↩` | `Ctrl + Shift + Enter` |
| Beautify / Format SQL | `⌘ I` | `Ctrl + I` |
| Commit Staged Changes | `⌘ S` | `Ctrl + S` |
| Discard Staged Changes | `⇧ ⌘ ⌫` | `Ctrl + Shift + Backspace` |
| Toggle Data / Structure | `⌃ ⌘ [` / `⌃ ⌘ ]` | `Ctrl + Alt + [` / `Ctrl + Alt + ]` |
| Toggle Right Details Panel | `Space` | `Space` |
| Toggle Left Sidebar | `⌘ 0` | `Ctrl + 0` |
| Duplicate Row / Refresh / Cancel | `⌘ D` / `⌘ R` / `⌘ .` | `Ctrl + D` / `Ctrl + R` / `Ctrl + .` |
| Truncate / Delete Table | `⌥ ⌫` / `⌘ ⌫` | `Alt + Backspace` / `Ctrl + Backspace` |
