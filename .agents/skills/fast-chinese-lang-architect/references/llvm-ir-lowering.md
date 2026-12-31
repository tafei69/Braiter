# LLVM 15+ IR 與多目標降階參考指南（「臻 / Braiter」`.bag`）

本文件提供 `fast-chinese-lang-architect` 的基準 **LLVM 15+ IR（Opaque Pointers `ptr`）**、**ARC 自動參考計數**、**`NaN` 防護與 `list` 佈局**、**頂層入口包裝** 與 **`<!DOCTYPE web>` 極簡 JS + CSS / `script{}` 輸出** 規則；實際專案可依語言演進客製調整。

---

## 1. 目標平台與名稱修飾（Name Mangling）

| 項目 | 規則 | 範例 |
| :--- | :--- | :--- |
| 目標三元組（預設） | 由平台抽象層填入（初期 Windows x64 MSVC） | `target triple = "x86_64-pc-windows-msvc"` |
| 程式入口 | 頂層敘述自動包進 `@main` | `define i32 @main()` |
| 純 ASCII 結構體 | `%struct.<Name>`（跨模組加前綴） | `Player` → `%struct.Player` |
| 含非 ASCII 識別符 | BMP 編碼為 `u<4位hex>`；超出 BMP 為 `U<8位hex>` | `玩家` → `@u_u73a9u5bb6` |
| 外部 C FFI / 擴充介面 | **不修飾**，原樣輸出 `@<sym>` | `@printf`、`@sqrt`、`@zeng_sqlite_open` |

> **混合命名防碰撞**：含非 ASCII 的符號加上獨立前綴 `u_`（或將字面 `u` 轉義為 `uu`），確保與純 ASCII 識別符單射無碰撞。

---

## 2. 基礎型別、列表與 `NaN` 佈局（LLVM 15+ `ptr`）

```llvm
%struct.ZengStr  = type { ptr, i64 }       ; text: Fat Pointer (data, byte_len)
%struct.ZengList = type { ptr, i64, i64 }  ; list: (data_ptr, len, cap) — ARC 管理
```
* `list guess:num` 降階為連續記憶體動態陣列（支援 `.add(x)` 攤銷 $O(1)$、`length()` 為 $O(1)$）。
* 預設不使用 `packed`（`<{ ... }>`），確保欄位對齊與 C ABI 相容。
* 靜態 `text` 字面量寫入 `.rodata`（常數區），**無需 ARC 引用計數**。

### `NaN` 檢測降階
當原始碼檢查 `temp.NaN` 時，LLVM IR 直接生成單一 IEEE 754 無序浮點比較指令：
```llvm
%is_nan = fcmp uno double %temp.val, %temp.val
br i1 %is_nan, label %nan.branch, label %valid.branch
```
* 編譯器靜態追蹤 `a:num` 所在區塊是否含有 `a.NaN` 檢查：若有則生成 `%nan.branch` 交由使用者處理並繼續執行；若無則於解析失敗處呼叫 `@zeng_halt_nan()` 安全暫停。

### ARC 自動參考計數 Hooks（極簡執行期）
```llvm
declare ptr  @zeng_arc_alloc(i64 %size, ptr %drop_fn)
declare void @zeng_arc_retain(ptr %obj)
declare void @zeng_arc_release(ptr %obj)
```
* 純值型別（`num` / `int` / `bool`）與靜態字串常數**不呼叫** ARC。
* 若逃逸分析確認物件未離開函式，直接以堆疊 `alloca` 取代 `@zeng_arc_alloc`。

---

## 3. `<!DOCTYPE app.windows>` 降階範例（對應 `SKILL.md` 第 3 節）

```llvm
target triple = "x86_64-pc-windows-msvc"

%struct.ZengList = type { ptr, i64, i64 }

@.str.prompt = private unnamed_addr constant [32 x i8] c"\E8\AB\8B\E8\BC\B8\E5\85\A5\E6\95\B8\E5\AD\97(1~100)\EF\BC\9A\00", align 1
@.str.nan    = private unnamed_addr constant [40 x i8] c"\E4\BD\A0\E8\BC\B8\E5\85\A5\E7\9A\84\E4\B8\8D\E6\98\AF\E6\95\B8\E5\AD\97\EF\BC\8C\E8\AB\8B\E9\87\8D\E6\96\B0\E8\BC\B8\E5\85\A5\0A\00", align 1

declare double @zeng_random_range(double, double)
declare double @zeng_input_num(ptr)
declare i32    @printf(ptr, ...)
declare void   @zeng_list_add_f64(ptr, double)
declare i64    @zeng_list_len(ptr)

; 頂層程式碼自動包裝進 @main
define i32 @main() {
entry:
  %guess = alloca %struct.ZengList, align 8
  %rnum  = call double @zeng_random_range(double 1.000000e+00, double 1.000000e+02)
  store %struct.ZengList zeroinitializer, ptr %guess, align 8
  br label %loop.body

loop.body:
  %p = getelementptr inbounds [32 x i8], ptr @.str.prompt, i64 0, i64 0
  %temp = call double @zeng_input_num(ptr %p)
  %is_nan = fcmp uno double %temp, %temp
  br i1 %is_nan, label %on.nan, label %check.range

on.nan:
  %m = getelementptr inbounds [40 x i8], ptr @.str.nan, i64 0, i64 0
  %i0 = call i32 (ptr, ...) @printf(ptr %m)
  br label %loop.body

check.range:
  %gt = fcmp ogt double %temp, 1.000000e+02
  %lt = fcmp olt double %temp, 1.000000e+00
  %oor = or i1 %gt, %lt
  br i1 %oor, label %loop.body, label %record

record:
  call void @zeng_list_add_f64(ptr %guess, double %temp)
  %hit = fcmp oeq double %temp, %rnum
  br i1 %hit, label %loop.exit, label %loop.body

loop.exit:
  ret i32 0
}
```
*(實作前端時，UTF-8 常數字串陣列長度由編譯器自動精確計算，避免手算誤差。)*

---

## 4. `<!DOCTYPE web>` 極簡 JS + CSS 與 `script{}` 輸出策略

1. **HTML 貼近語法降階**：`header:` / `body:` / `footer:` / `div.card:` 靜態編譯為直接呼叫 `document.createElement` 的精簡 DOM 建構程式，**不引入虛擬 DOM（VDOM）**。
2. **頁面設定與 CSS**：`title = "..."` 寫入 `<title>`；`css = "./style.css"` 與 `css = "https://..."` 輸出為標準 `<link rel="stylesheet">`，內嵌 `style { ... }` 萃取為獨立 `.css`。
3. **JS / TS 互操作**：`script{ ... }` 直接支援內嵌 JavaScript 或 TypeScript（TS 於建置期由編譯器進行型別剝離與轉譯）；`script{"../script/animation.js"}` 輸出為標準外部 `<script>`。
4. **細粒度響應式更新**：追蹤響應式 `var` / `list` 並直接更新對應 DOM 節點。

---

## 5. DWARF / PDB 除錯資訊與驗證指令

```powershell
# 1. 靜態語法與型別驗證（不產生機器碼）
opt -passes=verify -disable-output output.ll

# 2. 檢視 -O2 最佳化後的 IR
opt -passes="default<O2>" -S output.ll -o output.opt.ll

# 3. 編譯並連結為 Windows 原生執行檔（MSVC 工具鏈不需 -lm）
clang -O2 output.ll -o app.exe

# 4. 除錯建置（輸出 CodeView / PDB 供 Visual Studio 除錯器使用）
clang -g -gcodeview output.ll -o app.exe
```

> 後續若將文字 `.ll` 後端抽象層切換為 Rust `inkwell`（LLVM C API），請先透過 **Context7** 查詢目標 LLVM 版本與對應 `inkwell` crate 的最新 API 寫法。
