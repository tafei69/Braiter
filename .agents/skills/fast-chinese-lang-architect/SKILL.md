---
name: fast-chinese-lang-architect
description: >-
  設計與實作現代全端原生編譯（AOT）程式語言「臻（Braiter）」（副檔名 .bag，CLI braiter）的架構指南、新人友善語法規格、多目標文件類型（<!DOCTYPE web> / <!DOCTYPE script> / <!DOCTYPE app.windows> / <!DOCTYPE app.linux>）與 LLVM 15+ IR／ARC／JS+CSS 降階規範。
  當使用者在設計、實作、除錯或審查「臻（Braiter）」語言的 Rust 編譯器前端（UTF-8 Lexer、雙區塊語法縮排與大括號、Parser、AST、嚴格型別推論與 NaN/null/undefined 安全檢查）、多目標後端（LLVM 15+ IR、ARC 自動參考計數、Windows MSVC 連結、PDB Debug Info、極簡 JS+CSS 與 script{} 互操作）、常用內建函式庫或 ext 擴充系統時使用此 Skill。
---

# 「臻（Braiter）」現代全端原生程式語言開發規範

> **使用原則**：本文件為「臻（Braiter）」語言的設計基準與參考方法論；若使用者在專案中提出客製化語法、型別系統、記憶體策略或後端調整，**一律以使用者的明確決策優先**，並可視需要同步演進本 Skill。  
> **指令大全同步**：每次更動 CLI、語法、型別或內建函式時，一律同步更新 [docs/指令大全.md](../../../docs/指令大全.md)。

---

## 0. 專案定案總覽（Project Baseline）

| 項目 | 定案 |
| :--- | :--- |
| **語言名稱／副檔名／CLI** | 語言名稱：**臻（Braiter）**｜原始碼副檔名：`.bag`｜CLI 指令：`braiter`（如 `braiter build` / `braiter run` / `braiter check`） |
| **語言定位** | **淺顯易懂、不雜亂、好記且具獨創性的語法**（融合 Python/JS 親切感），內建**完整數學（階乘／統計／微積分）**，並透過 **`ext` 擴充系統**（`ext window`、`ext game.2d`、`ext game.3d`）一站式開發桌面視窗、2D/3D 遊戲與網頁前後端 *(註：不主打「快」作為賣點)* |
| **編譯器宿主語言** | **Rust（Stage 0 完整版，`stable-x86_64-pc-windows-msvc`）＋ 100% Braiter 自舉版（`selfhost/`，零 Rust）** |
| **原生後端管線** | `<!DOCTYPE app.windows>` / `app.linux` / `script` 採 **Cranelift 雙軌後端**（`braiter run` 直接 JIT；`braiter build` 輸出 COFF `.obj` 分兩步連結；`--emit-ir` 輸出 LLVM 15+ IR `.ll`）**＋ 零 Rust 純 C99 `-O2/-O3` 後端（`--backend c99` / `--emit-c`，連結單檔標頭 `runtime/braiter_c99_rt.h` 無鎖內嵌原子 ARC）** |
| **自動記憶體管理** | **ARC（自動參考計數，Swift 風格）**：無 GC 停頓、不需手動 `free`、執行期低開銷 |
| **網頁前端輸出** | `<!DOCTYPE web>` 預設編譯為**極簡最佳化 JavaScript + CSS**（零框架膨脹、直接操作 DOM 與 CSS）；內建 **`script{ ... }`** 直接相容 JavaScript 與 TypeScript |
| **目標平台與工具鏈** | 初期專注 **Windows x64 MSVC**（`x86_64-pc-windows-msvc`，搭配 VS Build Tools + 官方 LLVM `clang`/`lld-link`，產出 PDB 除錯符號）；平台層獨立封裝，預留擴充 Linux x64 |
| **外部文件查詢慣例** | 實作涉及 Rust 套件或特定版本 LLVM / `inkwell` API 時，優先透過 **Context7** 查詢對應版本的官方文件 |

### 四種目標宣告（File-Level `<!DOCTYPE ...>`）

| 檔案開頭宣告 | 目標用途 | 編譯輸出 | 核心能力與邊界檢查 |
| :--- | :--- | :--- | :--- |
| `<!DOCTYPE web>` | 網頁前端（原 `web.front`） | 極簡最佳化 JS + CSS | 貼近 HTML 的無 `<>` 語法（`header:`/`body:`/`footer:`）、外部或內寫 CSS、`script{}` 嵌入 JS/TS |
| `<!DOCTYPE script>` | 網頁後端（原 `web.back`） | LLVM IR → 原生高速執行檔 | `get`/`post` 路由、PHP 風格無 `<>` SSR（自動防 XSS）、JSON API、DB 擴充 |
| `<!DOCTYPE app.windows>` | Windows 原生程式 | LLVM IR → `.exe`（MSVC） | 檔案系統、CLI、桌面工具、原生系統 API |
| `<!DOCTYPE app.linux>` | Linux 原生程式（預留） | LLVM IR → Linux x64 ELF | 預留平台抽象層，供伺服器部署 |

---

## 1. 核心設計原則

1. **原生 AOT 與高速執行**：`app.windows`、`app.linux`、`script` 直接降階為 **LLVM 15+ IR**（不透明指標 `ptr`）並編譯為原生機器碼；`web` 編譯為極簡無框架負擔的 JS + CSS。禁止在原生目標使用直譯器或 VM。
2. **ARC 自動記憶體管理**：字串、列表（`list`）、物件預設由編譯器插入 ARC `retain` / `release`（搭配靜態逃逸分析省略多餘計數）；無 GC 停頓，新手不用碰指標或手動釋放記憶體。
3. **雙區塊語法與新人友善**：
   * **單行註解**：統一使用 `# ...`。
   * **兩種區塊寫法並存**：開發者可自由選擇**冒號＋縮排**（如 `header:`、`div.card:`、`loop:`、`if cond:`）或**大括號 `{}`**（如 `if cond { ... }`、`script{ ... }`、`func ... { ... }`）。
   * **頂層程式碼直接執行**：免寫 `func main()` 樣板，由編譯器自動包進入口函式。
   * **免分號換行（ASI）**：換行自動結束敘述，分號可選。
4. **嚴格型別與 `NaN` / 空值防護**：
   * 明確標註型別（例如 `var rnum:num = random(1, 100)`、`func add(a:num, b:num):num`）時採嚴格型別檢查；**變數後方未寫 `:型別` 時預設為 `any`**（可存放與重新賦予任意類型的值）。
   * **獨立列表宣告**：`list guess:num`（相當於空列表初始化，常用方法 `.add(x)`、`.length()`）。
   * **`NaN` 靜態／執行期防護規則**：`NaN` 用於檢查數字型別變數（`a:num`）是否收到非數字輸入。當 `a:num` 遇到非數字值時，編譯器／執行期會檢查所在程式區塊內是否存在 `a.NaN` 檢測（例如 `if a.NaN { ... }`）：**有檢測就放行繼續執行，沒檢測則直接暫停報錯**。
   * 預設不可為 `null` / `undefined`；允許空值須明確標記（或使用 `or` 提供預設值）。
   * 支援聯合型別（如 `type Status = "ok" | "error"`）與明確錯誤回傳（禁止堆疊展開 Exception）。
5. **貼近 HTML 的 `web` 語法與 JS/TS 互操作**：
   * 以 `title = "..."` 與 `css = "./style.css"`（或 `css = "https://..."`）設定頁面。
   * 直接沿用標準 HTML 標籤與屬性（如 `header:`、`body:`、`footer:`、`div.card:`、`a.headbutton(href = "...")`、`button.floatbtn(onclick(href = "..."))`、`input(placeholder = "...", bind = temp)`）。
   * 支援 `script{ ... }` 直接撰寫或 `script{"../script/animation.js"}` 引入 **JavaScript / TypeScript**。
6. **常用免導入，進階才擴充（`ext`）**：
   * 高頻基礎工具（`random`、完整 `math.*` / `stat.*` / `calc.*`、`time`、`sys`、`fs`、`print`、`input`、字串／列表／字典操作）**直接內建**，開檔即用。
   * 進階功能透過 **`ext`** 按需載入：`ext window`（`eframe`/`egui` 桌面視窗）、`ext game.2d`（2D 遊戲畫布）、`ext game.3d`（3D 透視渲染與攝影機），以及資料庫 `sqlite`、`jwt`、`crypto` 等。

---

## 2. 變數類型與精簡關鍵字表

### 變數類型（冒號後）

| 類型 | 語意 | 原生 LLVM IR 對應 | `web` JS 對應 |
| :--- | :--- | :--- | :--- |
| `num` | 數值型別（雙精度浮點，亦涵蓋一般整數使用） | `double`（純整數最佳化為 `i64`） | `number` |
| `int` | 精確 64 位元整數（可選） | `i64` | `number`（整數檢查） |
| `text` | UTF-8 不可變字串（ARC） | `%struct.ZengStr`（`ptr`, `i64`） | `string` |
| `bool` | 布林值（`true` / `false`） | `i1` | `boolean` |
| `any` | 任意類型（變數後方未寫 `:型別` 時預設為 `any`） | Tagged value（`%struct.ZengVal`） | `any` |
| `NaN` | 非數字狀態／檢測屬性（`a.NaN`） | `fcmp uno double %v, %v` | `Number.isNaN(a)` |
| `null` | 明確空值 | Tagged union / nullable `ptr` | `null` |
| `undefined` | 尚未定義或未給值 | Tagged union tag | `undefined` |

*(進階系統或 C FFI 邊界另保留 `i32`、`f32`、`u8`、`ptr` 等精確寬度型別。)*

### 精簡關鍵字表

| 分類 | 關鍵字 |
| :--- | :--- |
| **文件類型與模組** | `<!DOCTYPE ...>`、`use`、`ext`（進階按需擴充） |
| **宣告與資料** | `var`（可變）、`const`（固定）、`list`（獨立列表宣告）、`type`（結構／聯合型別）、`extend`（擴充方法） |
| **函式與流程** | `func`、`return`、`if`、`else`、`for`（範圍：`for x in 起點, 終點, 間隔`）、`in`、`while`、`loop`、`break`、`continue` |
| **邏輯與狀態值** | `and`、`or`、`not`、`true`、`false`、`NaN`、`null`、`undefined` |
| **網頁與後端** | `title`、`css`、`header`、`body`、`footer`、`script`（JS/TS）、`style`、`page`、`get`、`post`、`json` |

---

## 3. 官方 `.bag` 語法範例

### ① `<!DOCTYPE web>`（網頁前端 — 無 `<>`、支援 `css` 與 `script{}` JS/TS）

```zg
<!DOCTYPE web>

title = "網頁"
css = "./style.css"   # 也可以是 css = "https://..."

header:
	div.logo:
		a(href = "../picture/image.png")    # 同 a(href = "https://...")
		h3.title "網頁"
	div.button:
		a.headbutton(href = "https://...") "首頁"
		a.headbutton(href = "https://...") "功能"

body:
	div.card:
		h5 "小標"
		p "內文"
		button.floatbtn(onclick(href = "example.com")) "按我"
	div.card:
		h5 "小動畫"
		button.floatbtn:
			script{    # 也可以是 script{"../script/animation.js"}，支援 JS / TS
				console.log("動畫啟動！")
			}

footer:
	div.footerdiv:
		p.middletext "Not copyright yet 2026"
		p.righttext "聯絡"
		p.lefttext "你好"
```

### ② `<!DOCTYPE app.windows>`（猜數字 — `list`、`loop:`、`temp.NaN` 防護）

```zg
<!DOCTYPE app.windows>
# 猜數字
var rnum:num = random(1, 100)
list guess:num    # 獨立的列表宣告（方法：.add() / .length()）
var temp

loop:
	input(placeholder = "請輸入數字(1~100)：", bind = temp)

	if temp.NaN {
		print("你輸入的不是數字，請重新輸入")
		continue
	}

	if temp > 100 or temp < 1 {
		print("你輸入的不在範圍內，請重新輸入")
		continue
	}

	guess.add(temp)

	if temp == rnum {
		break
	}

print("答案是{rnum}，你猜了{guess.length()}次")
```

### ③ `<!DOCTYPE script>`（網頁後端 — 原生高速 SSR ＋ JSON API ＋ `ext`）

```zg
<!DOCTYPE script>

ext sqlite
var db = sqlite.open("app.db")

get "/shop" (req):
	var user = req.query("user") or "訪客"
	list items:text = ["機械鍵盤", "滑鼠墊", "螢幕支架"]

	page("臻 商店"):
		div.card:
			h1 "歡迎，{user}"
			ul:
				for item in items:
					li item

get "/api/users" (req) {
	return json(db.query("SELECT id, name FROM users"))
}
```

---

## 4. LLVM 15+ IR / ARC 與多目標後端規範

詳細 IR 降階對照、ARC Hook、`NaN` 檢測降階與 `web` 編譯注意事項見 [LLVM IR 與多目標降階參考指南](./references/llvm-ir-lowering.md)：

1. **LLVM 15+ 不透明指標（`ptr`）**：所有原生目標指標一律降階為 `ptr`（禁止舊式 `double*`）；結構欄位存取統一使用 `getelementptr inbounds %struct.<Name>, ptr %base, i32 0, i32 <idx>`。
2. **頂層敘述自動包裝**：`.bag` 免寫 `func main()`；編譯器自動將頂層可執行敘述包裝進未修飾的 `define i32 @main()` 並回傳 `0`。
3. **`NaN` 防護降階**：編譯器在 AST／型別檢查階段追蹤 `a:num` 所在區塊是否出現 `a.NaN` 判斷（LLVM IR 對應 `fcmp uno double %a, %a`）；若無防護且輸入無法解析為數字，直接觸發安全暫停。
4. **ARC 參考計數插入**：所有堆積配置的 `text`、`list`、動態物件由型別檢查器標記生命週期，Codegen 插入 `@zeng_arc_alloc` / `@zeng_arc_retain` / `@zeng_arc_release`；優先透過逃逸分析省略純區域暫存物件的計數操作。
5. **型別安全與防 XSS**：
   * `web` / `script` 字串插值輸出到 HTML 文字節點時預設自動跳脫（防 XSS）。
   * 編譯期禁止 `web` 呼叫本機檔案系統、`ext sqlite` 等後端專用能力。
6. **FFI 與 Debug Info**：底層 C FFI 維持零包裝直呼；PDB / DWARF Debug Metadata 保留原始 UTF-8 符號名稱。
7. **驗證門檻**：每次修改原生 Codegen 後，輸出的 `.ll` 須通過 `opt -passes=verify -disable-output` 驗證，並以 `clang -O2`（Windows x64 MSVC）連結執行確認輸出與效能。

---

## 5. C99 後端與自舉編譯器避坑清單

修改 `src/codegen/c99.rs`、`runtime/braiter_c99_rt.h` 或 `selfhost/*.bag` 時，務必逐項核對：

1. **區分運算子與字串 Token**：判斷 `)`、`}`、`]`、`,`、`:`、`=`、`[` 時，必須同時檢查 `kind == "OP"`（例如 `cgIsOp(")")`），絕不可只比對 `val`，否則像 `cgExpect(")")` 會把字串字面量 `")"` 誤認為結尾括號。
2. **雙區塊語法的 `INDENT`/`DEDENT` 處理**：在 `{ ... }` 大括號區塊迴圈內，必須跳過縮排詞法器產出的 `INDENT`/`DEDENT`（使用 `cgSkipBraceWS()`），並加上游標前進守衛避免無窮迴圈。
3. **全域變數賦值與容器初始化**：
   - `Stmt::Assign` 在函式內必須先查 `lookup_var`（包含全域表），不可只查區域表，否則會誤宣告區域變數遮蔽全域狀態（如 `cgPos`、`cgOutMain`）。
   - `Stmt::ListDecl` / `Stmt::MapDecl` 在 `main()` 中即使已於檔案頂部預宣告 `static ... = NULL;`，仍必須於 `main()` 內輸出 `= zg_slist_new()` / `zg_smap_new()`，不可跳過初始化。
4. **控制流區塊作用域**：`if` / `else` / `while` / `loop` / `for` 各自 push/pop 區域宣告表，避免兄弟區塊宣告同名區域變數時漏掉 C 型別宣告。
5. **字串插值與 C 碼字面量並存**：`split_interp` 與 `cgEmitStrLit` 遇到未閉合 `{`（掃到結尾 `depth > 0`，如 `"{ double "`、`") {"`）或空 `{}`（如詞法標點表）時，必須保留為純字串字面量。
6. **靜態常數字串生命週期**：不可在函式內用自動儲存期 compound literal 產生可回傳的 `ZgStr*`（會形成懸指標）；應於檔案頂部 Intern 為 `static ZgStr _zs_N` 並加上 `ZG_FLAG_IMMORTAL` 旗標。
7. **熱路徑冷熱分離與 `volatile` 規範**：僅於 `#ifdef ZG_MULTITHREADED` 對 ARC 計數使用原子／`volatile`，單執行緒預設路徑維持普通 `int64_t`；`zg_list_add` / `zg_list_set` 的擴容路徑須拆為 `ZG_NOINLINE` 冷函式以讓 GCC 提升 `data` 指標。
8. **Cranelift 最佳化設定**：`cranelift_jit.rs` 與 `cranelift_obj.rs` 的 `settings::builder()` 必須明確設定 `opt_level = "speed"` 與 `enable_alias_analysis = "true"`（預設為 `none`）。
9. **Bun 網站模板避坑**：在 `website/` 的 TypeScript 中撰寫含中文字串的程式碼區塊時，避免使用 `String.raw`（Bun 1.4.5 會將非 ASCII 字元轉譯成字面 `\uXXXX`），改用一般樣板字串並手動跳脫反斜線。
10. **原生 PE64 連結器與 `braiter_rt.dll`（Route 1）**：`src/codegen/pe_linker.rs` 直接將 Cranelift COFF `.obj` 連結為 Windows x64 PE32+ `.exe`（內建 `_start` 與 `__chkstk` stub、6-byte `jmp [rip+iat]` thunk、`.reloc` ASLR）；新增 `extern "C"` 執行期函式時須確保標記 `pub extern "C" fn` 以自動匯出至 `braiter_rt.dll`。
11. **TinyCC (`__TINYC__`) 相容性（Route 2）**：`runtime/braiter_c99_rt.h` 須保留 `#ifdef __TINYC__` 的 `#define __restrict restrict`、Win32 UTF-8／`CommandLineToArgvW` 動態載入與 Win64 原子計數實作；呼叫 `tcc.exe` 時須明確傳入 `-B`/`-I`/`-L`（避免 CJK 安裝路徑亂碼），且不可傳 GCC 專用的 `-O3`/`-march=native`/`-flto`。
12. **Winget 稀疏提交與 PowerShell 5.1 避坑**：提交 `microsoft/winget-pkgs` PR 務必使用 `git clone --depth 1 --filter=blob:none --sparse` 搭配 `git sparse-checkout set manifests/<letter>/<publisher>`，提交前強制檢查 `git diff --cached --name-status` 為 0 刪除；PowerShell 5.1 在 `$ErrorActionPreference = 'Stop'` 下會將 `git push` 的 stderr 進度訊息視為終止錯誤，改以檢查 `$LASTEXITCODE` 與 `git ls-remote` 驗證結果。
