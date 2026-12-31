/**
 * Braiter (臻) v1.0.0 — 官方完整參考文件資料層 & 語法高亮器
 */

export interface SiteMeta {
  name: string;
  version: string;
  tagline: string;
  fixedPointSha: string;
  testsPassed: number;
  fuzzCases: number;
}

export interface BenchmarkRow {
  runtime: string;
  primes: number;
  float: number;
  arc: number;
  total: number;
  highlight: boolean;
  note: string;
}

export interface SortBenchmarkRow {
  impl: string;
  mem: string;
  time: string;
  highlight: boolean;
}

export interface ReleaseNote {
  version: string;
  date: string;
  summary: string;
}

export interface HeroDemo {
  id: string;
  label: string;
  filename: string;
  code: string;
}

export interface LessonSection {
  heading: string;
  body: string;
  codeLang?: "zg" | "powershell";
  code?: string;
}

export interface LessonTable {
  caption: string;
  headers: string[];
  rows: string[][];
}

export interface LessonFaq {
  q: string;
  a: string;
}

export interface Chapter {
  id: string;
  num: string;
  group: string;
  title: string;
  summary: string;
  goals: string[];
  sections: LessonSection[];
  table?: LessonTable;
  tables?: LessonTable[];
  faqs?: LessonFaq[];
}

export interface SearchItem {
  title: string;
  summary: string;
  url: string;
  group: string;
}

export const SITE_META: SiteMeta = {
  name: "Braiter",
  version: "1.0.0",
  tagline: "淺顯好記的全端原生程式語言，內建零負擔記憶體安全、數學微積分與 272.6 KB 零 Rust 自舉編譯器。",
  fixedPointSha: "B197A446ACFC70BCB57CFAB478093F331D598E9F45DAFD64D7F8BB73795FAF97",
  testsPassed: 102,
  fuzzCases: 2062,
};

export const RELEASES: ReleaseNote[] = [
  {
    version: "1.0.0",
    date: "2026-12-31",
    summary: "Initial Braiter v1.0.0 release (.bag files, <!DOCTYPE script>): zero-external-toolchain Windows PE64 linker + braiter_rt.dll, bundled TinyCC fallback (1.6 MB), zero-burden automatic memory safety, 3-tier IEEE-754 Radix Sort (100M in 2.79 s), 3-stage self-hosting fixed point, and 8-language documentation.",
  },
];

export const BENCHMARKS: BenchmarkRow[] = [
  { runtime: "Braiter 1.0.0（--fast，NaN 安全 AVX2）", primes: 1, float: 5, arc: 0, total: 7, highlight: true, note: "保留 -fno-finite-math-only" },
  { runtime: "Braiter 1.0.0（預設 Strict IEEE）", primes: 1, float: 16, arc: 0, total: 18, highlight: true, note: "-O3 -std=c11 -march=native -flto" },
  { runtime: "JavaScript（Deno / V8）", primes: 11, float: 18, arc: 3, total: 33, highlight: false, note: "V8 JIT + 分代 GC" },
  { runtime: "JavaScript（Bun / JSC）", primes: 21, float: 19, arc: 7, total: 47, highlight: false, note: "JavaScriptCore JIT" },
  { runtime: "Python 3", primes: 90, float: 1109, arc: 6, total: 1207, highlight: false, note: "CPython 直譯器" },
];

export const SORT_BENCHMARKS: SortBenchmarkRow[] = [
  { impl: "C++ 手寫 uint32_t LSD Radix Sort", mem: "800 MB", time: "1.64 s", highlight: false },
  { impl: "Braiter 1.0.0 arr.sort()（IEEE-754 Radix Sort）", mem: "800 MB", time: "2.79 s（最壞 64-bit 浮點 3.38 s）", highlight: true },
  { impl: "Rust 1.100 Vec<i32>::sort_unstable()", mem: "400 MB", time: "2.94 s", highlight: false },
  { impl: "Rust 1.100 Vec<f64>::sort_unstable_by(f64::total_cmp)", mem: "800 MB", time: "5.33 s", highlight: false },
  { impl: "C++ (GCC 16) std::sort on int32_t", mem: "400 MB", time: "14.67 s", highlight: false },
  { impl: "C++ (GCC 16) std::sort on double", mem: "800 MB", time: "18.91 s", highlight: false },
];

export const HERO_DEMOS: HeroDemo[] = [
  {
    id: "native",
    label: "Native",
    filename: "hello.bag",
    code: `<!DOCTYPE app.windows>
ext math

var score: num = 0
input(type: num, bind: score)
if score.NaN {
    print("Please enter a valid number")
} else {
    list arr: num = [90, 72, score]
    arr.sort()
    print("min={arr[0]}, mean={stat.mean(arr)}")
}`,
  },
];

export const CHAPTERS: Chapter[] = [
  {
    id: "quickstart",
    num: "01",
    group: "入門基礎",
    title: "快速開始與安裝",
    summary: "安裝完整版 braiter 與零 Rust 自舉版 braiter_selfhost，建立 braiter.toml 專案骨架與啟用 VS Code 擴充。",
    goals: [
      "了解 braiter（完整 Rust 版）與 braiter_selfhost（272.6 KB 零 Rust 版）的差異",
      "使用 braiter init / check / run / build / dev 建立並執行專案",
      "安裝官方 VS Code 擴充 braiter-lang.braiter@1.0.0（LSP + DAP + 語境式高亮）",
    ],
    sections: [
      {
        heading: "從原始碼安裝或使用零 Rust 發行包",
        body: "執行一般 .bag 程式不需安裝 Rust：可直接使用 braiter_selfhost.exe（搭配 gcc）或發行包；若需修改編譯器原始碼或使用 Cranelift JIT、DAP、eframe GUI 與內建 SQLite，可透過 Cargo 安裝完整版 CLI。",
        codeLang: "powershell",
        code: `# 完整版 CLI（安裝至 %USERPROFILE%\\.cargo\\bin\\braiter.exe）
cargo install --path . --debug --force

# 統一執行期靜態庫（AOT build 使用）
cargo build -p braiter-rt --release

# 驗證 3 階段零 Rust 自舉不動點
powershell -ExecutionPolicy Bypass -File scripts\\bootstrap_verify.ps1`,
      },
      {
        heading: "建立第一個專案與執行",
        body: "專案根目錄具備 braiter.toml 時，check / run / build 皆可省略檔案路徑，自動讀取 entry 欄位。",
        codeLang: "powershell",
        code: `braiter init hello_braiter
cd hello_braiter
braiter check
braiter run
braiter build --backend c99 --fast -o dist/hello.exe`,
      },
      {
        heading: "標準 braiter.toml 設定格式",
        body: "braiter.toml 定義專案名稱、版本、進入點、目標文件類型、預設擴充與相依套件。",
        codeLang: "powershell",
        code: `[package]
name = "my_app"
version = "0.1.0"
entry = "main.bag"
doctype = "app.windows"

[extensions]
enable = []

[dependencies]
geo = "modules/geo.bag"`,
      },
      {
        heading: "第一支 Hello World 程式",
        body: "每個 .bag 檔的第一行必須宣告 <!DOCTYPE ...>。頂層程式碼直接執行，不需撰寫 func main()，亦免寫分號。",
        code: `<!DOCTYPE app.windows>
const APP: text = "Braiter 1.0.0"
print("你好，{APP}！1 + 2 = {1 + 2}")`,
      },
    ],
    tables: [
      {
        caption: "四種文件類型宣告（檔案第一行必填）",
        headers: ["宣告", "目標", "說明"],
        rows: [
          ["<!DOCTYPE app.windows>", "Windows 原生程式", "支援 braiter run (JIT) 與 braiter build (MSVC / C99 .exe)"],
          ["<!DOCTYPE app.linux>", "Linux 原生程式", "輸出 C99 / Linux ELF 或 LLVM 15+ IR (.ll)"],
          ["<!DOCTYPE web>", "網頁前端", "編譯為零框架 HTML / CSS / JS，自動 XSS 跳脫"],
          ["<!DOCTYPE script>", "網頁後端伺服器", "內建多執行緒 HTTP/HTTPS 伺服器、路由與持久化 store"],
        ],
      },
    ],
  },
  {
    id: "syntax",
    num: "02",
    group: "入門基礎",
    title: "語法、型別、控制流程與 NaN 防護",
    summary: "完整涵蓋註解、變數常數、全部基本與複合型別、運算子、雙區塊語法、迴圈、函式、錯誤處理、彈性命名參數與強制 NaN 防護。",
    goals: [
      "掌握 var / const、全部內建型別（num / int / text / bool / any / T? / func / weak）",
      "熟練雙區塊寫法（冒號縮排 : 與大括號 {}）、match 與三種迴圈",
      "了解 input 強制 .NaN 防護與命名參數 = / : 雙寫法",
    ],
    sections: [
      {
        heading: "註解、變數、常數與字串插值",
        body: "支援 # 單行註解與 /* ... */ 多行註解。未標註 :型別 的 var 預設為 any；const 變數在 check 階段禁止重新指派。字串同時支援雙引號與單引號，並支援 {expr} 內嵌插值與 \\n、\\t、\\r、\\\"、\\'、\\\\ 跳脫。",
        code: `<!DOCTYPE app.windows>
# 單行註解
/* 多行註解 */
const MAX: num = 100
var x: num = 10
var n: int = 42
var name: text = "臻"
var ok: bool = true
var dyn = "預設為 any，可改放任意型別"
var maybe: num? = null
print("{name} 的分數={x}，備案={maybe ?? 0}，布林={ok}")`,
      },
      {
        heading: "雙區塊寫法、條件判斷與 match",
        body: "同一檔案內可自由混用冒號縮排（:）或大括號（{}）。match 支援數值、文字、代數列舉變體以及 else / _ 預設分支。",
        code: `<!DOCTYPE app.windows>
var score: num = 85
if score >= 90 {
    print("優等")
} else if score >= 60:
    print("及格")
else:
    print("再加油")

var msg: text = score >= 60 ? "PASS" : "RETRY"
match msg {
    "PASS" { print("通過") }
    else { print("未通過") }
}`,
      },
      {
        heading: "三種迴圈與 break / continue",
        body: "for i in 起點, 終點, 間隔 為閉區間（起點與終點皆包含），支援正負間隔且間隔不可為 0。亦支援 for item in list、while 與無限迴圈 loop。",
        code: `<!DOCTYPE app.windows>
var sum: num = 0
for i in 1, 5, 1:
    sum += i
print("1..5 總和 = {sum}")

var k: num = 0
loop {
    k += 1
    if k == 2 { continue }
    if k == 4 { break }
    print("k={k}")
}`,
      },
      {
        heading: "函式、預設參數、箭頭函式與錯誤處理",
        body: "func 支援前向宣告、文字參數／回傳與預設參數值；單行函式可用箭頭語法 x => expr 或 (a, b) => expr；錯誤攔截使用 try / catch / finally / throw。",
        code: `<!DOCTYPE app.windows>
func greet(name: text = "訪客"): text {
    return "你好，{name}"
}
var dbl = x => x * 2
print("{greet()} | {dbl(7)}")

try {
    throw "發生測試錯誤"
} catch err {
    print("攔截：{err}")
} finally {
    print("收尾完成")
}`,
      },
      {
        heading: "彈性命名參數與強制 NaN 防護",
        body: "函式呼叫、結構體建構、網頁與視窗屬性皆同時支援 = 與 : 兩種分隔符，並允許 type、list、map、for 等上下文關鍵字作參數名（例如 input(type: num, bind: x) 與 Point(x: 3, y: 4)）。顯式 :num / :int 變數接收 input() 後，同區塊內必須存在 var.NaN 檢查。",
        code: `<!DOCTYPE app.windows>
var abc: num = 0
input(type: num, bind: abc)
if abc.NaN {
    print("非數字輸入，已安全擋下")
} else {
    print("收到：{abc}")
}`,
      },
    ],
    tables: [
      {
        caption: "支援型別一覽",
        headers: ["型別", "底層語意 / 說明"],
        rows: [
          ["num", "IEEE-754 雙精度浮點數（同時涵蓋整數；C99 最佳化可自動將純整數區域變數降階為 int64_t）"],
          ["int", "64 位元有號整數（i64 / int64_t）"],
          ["text", "UTF-8 字串（C99 具 24-byte SSO、256-slot Slab 與 O(1) ASCII length）"],
          ["bool", "布林值 true / false（原生執行輸出為 1 / 0；list<bool> 自動使用 1-byte ZgBList）"],
          ["any", "未標註型別時的預設動態型別"],
          ["null / T?", "空值與可選型別（搭配 ?? 空值合併運算子，如 opt ?? 0）"],
          ["undefined / NaN", "未定義狀態與非數字檢測屬性（x.NaN）"],
          ["list<T> / map<K, V>", "泛型與巢狀容器（亦支援舊式 list xs:num / map m:num）"],
          ["func(T1, T2): R", "一級函式與環境捕獲閉包型別"],
          ["weak T", "弱參考型別，用於打破 ARC 循環參考"],
          ["Task<T> / Channel<T> / Mutex<T>", "併發任務、執行緒安全通道與互斥鎖容器"],
        ],
      },
      {
        caption: "運算子一覽",
        headers: ["類別", "運算子", "說明"],
        rows: [
          ["算術", "+ - * / % ** n!", "四則、取餘數、次方；後置階乘 n! 需宣告 ext math"],
          ["指派", "= += -= *= /= %=", "指定與複合指派（支援變數與結構體欄位）"],
          ["比較", "== != < <= > >=", "== 與 != 亦支援 text 內容比較"],
          ["邏輯 / 空值 / 三元", "and or not ?? cond ? a : b", "布林邏輯、空值備案與條件運算式"],
        ],
      },
    ],
  },
  {
    id: "containers-text",
    num: "03",
    group: "入門基礎",
    title: "清單、字典與 UTF-8 字串（list / map / text）",
    summary: "完整收錄 list / list:text / list<bool>（含高速 Radix Sort 與高階管線）、O(1) FNV-1a map 與全部 18 個 text 方法。",
    goals: [
      "熟練動態清單、文字清單、1-byte 布林清單與 list.reserve(n) / list.sort()",
      "使用 map 字典的 O(1) FNV-1a Hash Table 操作",
      "掌握 UTF-8 字串方法、轉型函式與 typeof(x)",
    ],
    sections: [
      {
        heading: "清單（list）與 v1.0.0 高速排序",
        body: "list 支援字面量初始化、安全索引讀寫、reserve(n) 預配置與高階函式管線。注意使用表達式（如 split()）初始化清單時，請寫 var lines: list<text> = src.split(\"\\n\")。C99 與 Rust 執行期的 list.sort() 皆採用 3 層混合排序：小陣列 Insertion Sort、中陣列／OOM 降級 Introsort、大陣列（n >= 2048）8-bit Skip-Pass IEEE-754 LSD Radix Sort；list<bool> 則走 256-bucket memset Counting Sort。",
        code: `<!DOCTYPE app.windows>
list nums: num = [30, 10, 50, 20, 40]
nums.reserve(100)
nums.sort()
print("min={nums.first()}, max={nums.last()}")

var doubled = nums.map(x => x * 2)
var big = doubled.filter(x => x >= 60)
var total: num = big.reduce((acc, x) => acc + x, 0)
print("sum(>=60) = {total}")`,
      },
      {
        heading: "字典（map）",
        body: "C99 後端底層採用 64-bit FNV-1a 開放定址法 Hash Table（2 的次方容量、tombstone 刪除、70% 負載自動 rehash），查詢與更新皆為 O(1)。在雙引號插值內讀取鍵名請改用單引號。",
        code: `<!DOCTYPE app.windows>
map ages: num = { "小明": 18, "小華": 20 }
ages["小美"] = 22
print("小明={ages['小明']}, has={ages.has('小華')}, len={ages.length()}")
ages.remove("小華")
var ks: list<text> = ages.keys()
print("keys count = {ks.length()}")`,
      },
      {
        heading: "UTF-8 字串（text）與轉型工具",
        body: "text.length() 計算真實 UTF-8 字元數而非 byte 數，中英文混合皆準確；另提供 toText(n)、toNum(s) 與 typeof(x)。",
        code: `<!DOCTYPE app.windows>
var s: text = "  Hello, 臻語言!  ".trim()
print("len={s.length()}, upper={s.upper()}")
print("slice={s.slice(0, 5)}, has={s.contains('臻')}")
var parts: list<text> = "a,b,c".split(",")
print("joined={parts.join(' | ')}, num={('42').toNum() + 8}, type={typeof(s)}")`,
      },
    ],
    tables: [
      {
        caption: "list / list<text> / list<bool> 全部方法",
        headers: ["方法", "說明"],
        rows: [
          ["add(v) / pop()", "尾端新增元素；移除並回傳尾端元素"],
          ["shift() / unshift(v)", "移除並回傳首個元素；在開頭插入元素"],
          ["first() / last()", "讀取首個或最後一個元素"],
          ["length() / clear() / reserve(n)", "取得長度、清空清單、預配置容量"],
          ["contains(v) / indexOf(v)", "檢查存在（bool）或回傳索引（不存在回 -1）"],
          ["slice(start, end) / join(sep)", "擷取子清單；將元素以分隔字串接合"],
          ["sort() / reverse()", "就地排序（IEEE-754 Radix/Introsort；bool 為 Counting Sort）與反轉"],
          ["map / filter / reduce", "高階轉換、篩選與折疊（支援箭頭函式 x => ...）"],
          ["find / some / every", "搜尋首筆符合元素、是否存在任一符合、是否全部符合"],
        ],
      },
      {
        caption: "map 全部方法",
        headers: ["方法", "說明"],
        rows: [
          ["m[k] / m[k] = v", "O(1) 讀取與寫入（不存在的鍵回傳預設值）"],
          ["has(k) / remove(k)", "檢查鍵是否存在；刪除指定鍵"],
          ["keys() / length() / clear()", "取得排序後鍵名清單（list<text>）、鍵值數量、清空字典"],
        ],
      },
      {
        caption: "text 全部方法與全域轉型",
        headers: ["方法 / 函式", "說明"],
        rows: [
          ["length() / charAt(i)", "UTF-8 字元數；取得第 i 個字元"],
          ["upper() / lower() / trim()", "轉大寫、轉小寫、去除前後空白"],
          ["slice(a, b) / split(sep)", "擷取子字串；切割回傳 list<text>"],
          ["indexOf(s) / lastIndexOf(s)", "首次或最後一次出現索引（找不到回 -1）"],
          ["contains(s) / startsWith(s) / endsWith(s)", "包含、前綴、後綴檢查（回傳 bool）"],
          ["replace(o, n) / replaceAll(o, n)", "取代符合子字串"],
          ["repeat(n) / padStart(n, c) / padEnd(n, c)", "重複字串與左右補齊"],
          ["toNum() / toNum(s) / toText(n) / typeof(x)", "文字數值互轉與執行期型別名稱查詢"],
        ],
      },
    ],
  },
  {
    id: "types-arc",
    num: "04",
    group: "進階核心",
    title: "結構體、泛型、列舉、閉包與自動記憶體安全",
    summary: "涵蓋 type / extend、泛型單態化、代數 enum 與窮舉 match、一級閉包、ARC / weak、v1.0.0 五大零負擔記憶體安全保障與執行期 Stack Trace。",
    goals: [
      "設計可擴充的 type / extend 與泛型 Box<T> / func id<T>",
      "使用代數 enum 搭配窮舉 match 解構",
      "理解 ARC / weak 與 v1.0.0 免生命週期標註的 5 大記憶體安全保證",
    ],
    sections: [
      {
        heading: "結構體（type）、方法擴充（extend）與泛型單態化",
        body: "type 支援大括號與縮排兩種宣告；建構支援具名參數（= 或 :）與位置參數。extend 為結構體新增方法（內部透過 this 存取欄位）。泛型結構體與函式在編譯期自動單態化，無執行期装箱成本。",
        code: `<!DOCTYPE app.windows>
type Box<T> {
    item: T
}
extend Box<T> {
    func get(): T {
        return this.item
    }
}
var b: Box<num> = Box<num>(item: 42)
print("Box = {b.get()}")`,
      },
      {
        heading: "代數列舉（enum）、窮舉 match 與閉包",
        body: "enum 變體可攜帶型別化欄位，match 會在編譯期強制檢查窮舉性。一級閉包支援捕獲外層環境變數。",
        code: `<!DOCTYPE app.windows>
enum Shape {
    Circle(r: num),
    Rect(w: num, h: num),
    Point
}
var s: Shape = Shape.Rect(w: 4, h: 5)
match s {
    Shape.Circle(r) -> print("r={r}")
    Shape.Rect(w, h) -> print("area={w * h}")
    Shape.Point -> print("pt")
}

func makeAdder(base: num): func(num): num {
    return func(x: num): num { return x + base }
}
var add10 = makeAdder(10)
print("add10(5) = {add10(5)}")`,
      },
      {
        heading: "ARC、weak 弱參考與執行期 Stack Trace",
        body: "Braiter 以無 GC 停頓的 ARC 自動管理記憶體，並提供 weak(obj) 與 w.upgrade() 打破循環參考。除零、取餘數零、越界、空值解參考與未攔截 throw 會回報精準的 .bag 檔名、行號、欄號與呼叫堆疊。",
        code: `<!DOCTYPE app.windows>
type Node {
    val: num
    parent: weak Node
}
var root: Node = Node(val: 1, parent: null)
var w: weak Node = weak(root)
print("strong={arc.strongCount(root)}, weak={arc.weakCount(root)}")
arc.release(root)
print("after release: {w.upgrade() == null}")`,
      },
    ],
    tables: [
      {
        caption: "v1.0.0 五大零負擔自動記憶體安全機制（免 'a 生命週期註記）",
        headers: ["保護機制", "層級", "說明"],
        rows: [
          ["Use-After-Free / Double-Free 攔截", "編譯期 (checker.rs)", "追蹤 arc.release(x) 與 ffi.free(p)；釋放後讀寫、重複釋放或迴圈釋放外層變數即報錯（重新 = 賦值或迴圈區域變數合法）"],
          ["Data Race 攔截", "編譯期 (checker.rs)", "spawn { ... } 內禁止修改外層變數或捕獲非 Send 可變容器（list/map/一般結構），強制改用 const / Mutex<T> / Channel<T>"],
          ["Iterator Invalidation 攔截", "編譯期 (checker.rs)", "for x in arr 期間禁止對 arr 呼叫 add/pop/clear/sort/reverse/shift/unshift/remove 或重新指派"],
          ["ARC 強參考循環偵測", "編譯期 (checker.rs)", "跨多個結構的強循環（A <-> B）直接報錯要求改用 weak；單一結構自指強欄位發出警告"],
          ["Checked Alloc / RAII / 自動原子 ARC", "執行期 (C99 後端)", "zg_xmalloc/zg_xcalloc/zg_xrealloc_arr 防溢位與 OOM；早退 return 自動釋放非逃逸 list/map；script/spawn 自動啟用 ZG_MULTITHREADED"],
        ],
      },
      {
        caption: "ARC 控制 API",
        headers: ["API", "說明"],
        rows: [
          ["weak(obj) / w.upgrade()", "建立弱參考；目標存活時回傳物件，否則回傳 null"],
          ["arc.retain(x) / arc.release(x)", "手動增減參考計數（歸零即釋放）"],
          ["arc.strongCount(x) / weakCount(x) / liveCount()", "查詢強參考數、弱參考數與全域存活 ARC 物件總數"],
        ],
      },
    ],
  },
  {
    id: "stdlib-concurrency",
    num: "05",
    group: "進階核心",
    title: "併發模型與生產級標準庫",
    summary: "涵蓋 async/await/spawn/Channel/Mutex，以及內建 SQLite db.*、fs.*（含串流）、bytes.*、csv.*、toml.*、zip.*、regex.*、crypto.*、auth.*、http.*、ws.*、json.*、url.*、path.*、time.*、sys.*、process.* 與 log.*。",
    goals: [
      "撰寫通過 Data Race 靜態檢查的多執行緒任務",
      "使用內建 SQLite、檔案串流、二進位緩衝區與壓縮檔模組",
      "呼叫 HTTPS/TLS 用戶端、WebSocket、JWT 驗證與密碼雜湊",
    ],
    sections: [
      {
        heading: "async / await / spawn / Channel / Mutex",
        body: "spawn 內僅允許存取 const、Task、Channel<T> 與 Mutex<T>，在編譯期即杜絕資料競爭。Channel 提供執行緒安全訊息傳遞，Mutex 提供原子更新 update(x => ...)。",
        code: `<!DOCTYPE app.windows>
async func square(n: num): num {
    return n * n
}
var t = square(8)
var ch: Channel<num> = channel<num>()
var m: Mutex<num> = mutex<num>(10)
var worker = spawn {
    ch.send(42)
    m.update(x => x + 5)
    return 1
}
print("t={await t}, ch={ch.recv()}, m={m.get()}")
var _ = await worker`,
      },
      {
        heading: "內建 SQLite（db.*）與交易管理",
        body: "不需安裝外部資料庫。db.open(\":memory:\") 或指定檔案路徑即可執行參數化 SQL 查詢與 ACID 交易（begin / commit / rollback）。注意變數型別為 Db。",
        code: `<!DOCTYPE app.windows>
var conn: Db = db.open(":memory:")
db.exec(conn, "CREATE TABLE items (id INTEGER, name TEXT, price INTEGER)")
db.begin(conn)
db.execParams(conn, "INSERT INTO items VALUES (1, ?1, ?2)", ["Keyboard", "1200"])
db.commit(conn)
print("sum = {db.queryNum(conn, 'SELECT SUM(price) FROM items')}")
print("top = {db.queryScalar(conn, 'SELECT name FROM items LIMIT 1')}")
db.close(conn)`,
      },
      {
        heading: "檔案、二進位、結構化格式與網路工具",
        body: "內建 UTF-8 檔案讀寫、分塊串流 I/O、bytes 二進位操作、CSV/TOML/JSON 解析、ZIP 壓縮、HTTPS/TLS 請求與雙向 WebSocket。",
        code: `<!DOCTYPE app.windows>
var raw = bytes.fromText("Braiter")
bytes.push(raw, 33)
print("{bytes.toText(raw)} -> {bytes.toHex(raw)}")

var cfg: text = "[pkg]\\nname = \\"braiter\\""
print("toml={toml.get(cfg, 'pkg.name')}, uuid={crypto.uuid()}")
print("now={time.format('YYYY/MM/DD HH:mm:ss')}")`,
      },
    ],
    tables: [
      {
        caption: "併發 API",
        headers: ["語法 / 方法", "說明"],
        rows: [
          ["async func f(...): R / spawn { ... } / await t", "宣告背景函式、啟動輕量任務、等待 Task<R> 結果"],
          ["channel<T>()", "send(v)、recv()、tryRecv()、close()"],
          ["mutex<T>(init)", "get()、set(v)、update(x => ...)"],
        ],
      },
      {
        caption: "生產級標準庫模組完整清單",
        headers: ["模組", "全部方法"],
        rows: [
          ["db.*（SQLite）", "open, exec, execParams, query, queryParams, queryScalar / scalar, queryNum, begin, commit, rollback, close"],
          ["fs.*", "readText, writeText, appendText, exists, delete, mkdir, listDir, openRead, openWrite, readChunk, writeChunk, close"],
          ["bytes.*", "new, fromText, toText, toHex, fromHex, readFile, writeFile, len, get, set, push, concat, slice"],
          ["json.* / csv.* / toml.*", "json.{get, has, pretty, valid}；csv.{parse, rowCount, readFile}；toml.{get, toJson}"],
          ["zip.*", "create, addText, readText, list"],
          ["regex.*", "test(pat, s), find(pat, s), replace(pat, s, rep), count(pat, s)"],
          ["crypto.*", "uuid, sha256, hmac(key, msg), token(bytes), base64Encode, base64Decode"],
          ["auth.*", "sign(payload, secret), verify(bearerOrJwt, secret), hashPassword(pw), verifyPassword(pw, hash)"],
          ["http.*（HTTPS/TLS）", "get, post, put, delete, request(method, url, body, headers), status"],
          ["ws.*", "connect(url), send(ws, msg), recv(ws), close(ws), startEchoServer(port)"],
          ["url.* / path.* / log.*", "url.{encode, decode}；path.{join, ext, name, dir}；log.{info, warn, error}"],
          ["time.*", "now, ms, iso, year, month, day, hour, minute, second, format(\"YYYY/MM/DD HH:mm:ss\")"],
          ["sys.* / process.*", "sys.{os, cwd, env, sleep, exec, execCode, argc, arg, readLine, readExact, printRaw}；process.{run, pid, exit}"],
        ],
      },
    ],
  },
  {
    id: "math-science",
    num: "06",
    group: "進階核心",
    title: "數學、統計、微積分與向量（math / ext math）",
    summary: "基礎 math.* 與 random() 免匯入即可使用；進階階乘 n!、組合數論、對數雙曲、常態分佈、stat.*、calc.* 與 vec.* 需宣告 ext math。",
    goals: [
      "區分免匯入基礎數學與需 ext math 的進階數理模組",
      "將使用者定義函式直接傳給 calc.diff / calc.integrate / calc.root",
    ],
    sections: [
      {
        heading: "基礎數學與 ext math 實驗室",
        body: "ext math 同時適用於 app.windows、app.linux、web 與 script 全目標。",
        code: `<!DOCTYPE app.windows>
ext math

func f(x: num): num {
    return x * x
}

print("rand={random(1, 6)}, sqrt(81)={math.sqrt(81)}, 5!={5!}, C(6,2)={math.comb(6, 2)}")
list xs: num = [70, 80, 90, 100]
print("mean={stat.mean(xs)}, median={stat.median(xs)}, stdev={stat.stdev(xs)}")
print("f'(3)≈{calc.diff(f, 3)}, ∫0..3 x²dx≈{calc.integrate(f, 0, 3)}")
print("len3={vec.len3(3, 4, 12)}")`,
      },
    ],
    tables: [
      {
        caption: "數學、統計、微積分與向量完整 API",
        headers: ["模組", "需 ext math", "常數與函式"],
        rows: [
          ["random / 基礎 math.*", "否", "random(lo, hi)、PI, E, TAU、abs, floor, ceil, round, trunc, sign, sqrt, pow, min, max, hypot, clamp, lerp, sin, cos, tan, atan2, deg, rad"],
          ["進階 math.* / n!", "是", "n!, fact, comb, perm, gcd, lcm, asin, acos, atan, sinh, cosh, tanh, cbrt, log, ln, log2, exp, normPdf, normCdf"],
          ["stat.*", "是", "sum, mean, median, mode, variance, stdev, rms, min, max, range, percentile, cov, corr, linregSlope, linregIntercept, zscore"],
          ["calc.*", "是", "diff(fn, x), diff2(fn, x), integrate(fn, a, b), simpson(fn, a, b, n), root(fn, guess), bisect(fn, a, b), limit(fn, x)"],
          ["vec.*", "是", "len2, len3, dot2, dot3, dist2, dist3, angle2"],
        ],
      },
    ],
  },
  {
    id: "web",
    num: "07",
    group: "全端開發",
    title: "網頁前端（<!DOCTYPE web>）",
    summary: "免寫 <> 尖括號！直覺編寫 HTML5、SVG、響應式狀態、6 種 bind、component/slot、chart、fetch、WebSocket、SPA 路由與無障礙檢查。",
    goals: [
      "使用縮排標籤、style{}、include 與 component/slot 打造響應式網站",
      "運用 chart、fetch、ws、storage、theme 與 Hash SPA router",
    ],
    sections: [
      {
        heading: "響應式狀態、元件與事件",
        body: "<!DOCTYPE web> 禁止呼叫 fs、sqlite 與 ffi。編譯為零框架 HTML/CSS/JS，內建 XSS 自動跳脫，並暴露 window.__braiter = { render, get, set } 供 script{} 雙向互操作。input(type: num, bind: v) 會自動輸出標準 HTML type=\"number\"。",
        code: `<!DOCTYPE web>
lang = "zh-TW"
title = "計數器"
var count: num = 0
computed doubled = count * 2

component Badge(text: text):
    span.badge "{text}"

body:
    main.card:
        h1 "臻網頁計數器"
        Badge(text = "即時響應")
        p "目前：{count}，兩倍：{doubled}"
        input(type: num, placeholder: "輸入數字", bind: count)
        button(onclick = { count += 1 }) "+1"`,
      },
      {
        heading: "圖表、連線、SPA 路由與無障礙檢查",
        body: "原生 SVG chart 支援 line / bar / area / pie，免第三方 JS 圖表庫；braiter check 會針對缺 alt 的 <img>、空 <button> 與缺標籤的 <input> 發出非阻斷式無障礙警告。",
        code: `<!DOCTYPE web>
list scores: num = [60, 75, 88, 95]
list labels: text = ["Q1", "Q2", "Q3", "Q4"]
body:
    nav:
        link(to = "/") "首頁"
        link(to = "/stats") "統計"
    router:
        route "/":
            p "目前路徑：{nav.path}"
        route "/stats":
            chart(type = "bar", data = scores, labels = labels, height = 220, title = "季度表現")
        route "*":
            p "找不到頁面"`,
      },
    ],
    tables: [
      {
        caption: "<!DOCTYPE web> 完整語法總覽",
        headers: ["類別", "語法 / API"],
        rows: [
          ["頁面設定與樣式", "lang, title, icon, meta(...), css = \"...\", style{ ... }, include \"comp.bag\""],
          ["元件與生命週期", "component Name(p:type = def): ... slot、computed x = expr、watch x -> { ... }、on mount:"],
          ["模板控制", "if / else、match、for item in list、for (item, i) in list、for i in a, b, s、raw \"...\""],
          ["綁定與屬性", "bind（text/number/range/checkbox/radio/select/textarea）、:class、:style、:disabled、aria-*、role"],
          ["圖表與連線", "chart(type/data/labels/height/color/title)、fetch.{get/post/put/delete} -> (data, err)、ws name \"wss://...\""],
          ["狀態與路由", "storage.{get, set, remove, clear}、net.online、theme.{mode, set, toggle}、router / route / link(to=...) / nav.{path, go}"],
          ["JS 互操作", "script{ ... }、script(type = \"module\"){ ... }、script{\"./file.js\"}、window.__braiter.{render, get, set}"],
        ],
      },
    ],
  },
  {
    id: "script",
    num: "08",
    group: "全端開發",
    title: "後端伺服器與 HTTPS（<!DOCTYPE script>）",
    summary: "用最精簡的語法啟動多執行緒 HTTP/HTTPS 原生伺服器，內建中介層、路由、表單/JSON 解析、CORS、靜態掛載、免 SQL 資料倉 store 與排程。",
    goals: [
      "設定 port、cors、static 與 server.tls 原生 HTTPS",
      "熟練 req.* / res.* / store.* 與 after / every 背景排程",
    ],
    sections: [
      {
        heading: "REST API、CORS、靜態檔與持久化 store",
        body: "每個 TCP 連線自動開啟執行緒並發處理，C99 後端會自動啟用 #define ZG_MULTITHREADED 1 確保參考計數安全。直接 return { ... } 會自動序列化為 application/json。",
        code: `<!DOCTYPE script>
port = 3000
cors = true
static "/web" -> "./dist"
store.load("dist/app_db.json")

before:
    print("[{req.method()}] {req.path()}")

get "/hello/:name":
    var visits: num = store.inc("visits")
    return { "ok": true, "greeting": "你好，{req.param('name')}！", "visits": visits }

post "/api/notes":
    var txt: text = req.json("text")
    if txt == "" {
        return res.error(400, "缺少 text")
    }
    var total: num = store.push("notes", txt)
    store.save("dist/app_db.json")
    res.status(201)
    return { "ok": true, "total": total }`,
      },
    ],
    tables: [
      {
        caption: "script 伺服器完整 API",
        headers: ["類別", "語法 / 方法"],
        rows: [
          ["伺服器設定", "port = 3000（可由 BRAITER_PORT 覆寫）、cors = true、static \"/web\" -> \"./dist\"、server.tls(cert, key)"],
          ["路由與排程", "before:、get / post / put / patch / delete / any \"/path/:id\":（(req) 可省略）、after ms:、every ms:"],
          ["req.*", "param(k), query(k), queryOr(k, def), body(), form(k), json(path), jsonOr(path, def), header(k), cookie(k), method(), path()"],
          ["res.*", "ok(s), html(s), json(v), file(p), redirect(url), error(code, msg), status(n), header(k, v), cookie(k, v)"],
          ["store.*", "set, get, getOr, has, del, inc, dec, push, allJson, count, removeAt, clear, save, load"],
        ],
      },
    ],
  },
  {
    id: "desktop-game",
    num: "09",
    group: "桌面與遊戲",
    title: "桌面 GUI 與 2D/3D 遊戲（ext window / ext game）",
    summary: "用 ext window 製作原生中文桌面軟體（含虛擬捲動萬列表格、選單列、畫布與對話框）；用 ext game 開發 2D+3D 融合遊戲（含紋理、OBJ/glTF 模型、音訊與陰影）。",
    goals: [
      "掌握 ext window 全部排版／表單／系統對話框與剪貼簿元件",
      "掌握 ext game 統一 2D+3D 繪圖、投影、碰撞、資源載入與無頭測試",
    ],
    sections: [
      {
        heading: "桌面視窗：ext window",
        body: "底層由 eframe / egui 驅動，自動載入系統 CJK 中文字體（可用 BRAITER_FONT 覆寫），設 BRAITER_HEADLESS=1 可執行自動化無頭測試。",
        code: `<!DOCTYPE app.windows>
ext window
var count: num = 45
var tab: text = "主頁"
window "控制面板" (600 x 440):
    theme = "dark"
    menubar:
        menu "檔案":
            item "說明" -> { dialog.message("關於", "Braiter 1.0.0") }
    tabs(bind = tab):
        tab "主頁":
            card "能量":
                label "目前：{count}%"
                progress count
                slider "調整" (min = 0, max = 100, bind = count)
                button "+10" -> { count += 10 }`,
      },
      {
        heading: "2D + 3D 融合遊戲引擎：ext game",
        body: "2D 與 3D 統一整合於 ext game（保留 ext game.2d / game.3d 與 draw3d.* / hit3d.* 向下相容別名），支援逐像素 Z-Buffer、OpenGL 加速、紋理 Sprite、.obj / .gltf / .glb 模型、PCM 音效、視錐剔除與平面投影陰影。",
        code: `<!DOCTYPE app.windows>
ext game
stage "Braiter 2D+3D" (800 x 540):
    var a: num = 0
    on start:
        camera.fov(60)
        light.set(0.5, 0.85, -0.45, 0.25)
    on update(dt):
        a += dt
    on draw:
        camera.lookAt(0, 3.2, -8.5, 0, 0.9, 0)
        draw.clear("#090d1a")
        draw.grid(7, 1, "#1e293b")
        draw.box(0, 1, 0, 1.5, 1.5, 1.5, a * 0.4, a, 0.1, "#38bdf8")
        draw.label3d(0, 2.4, 0, "CORE", 1, "#e0f2fe")
        draw.text(16, 16, "FPS: {math.round(stage.fps())}", 2, "#e2e8f0")`,
      },
    ],
    tables: [
      {
        caption: "ext window 全部元件與系統 API",
        headers: ["類別", "元件 / API"],
        rows: [
          ["容器與排版", "theme = \"dark|light\", row:, col:, card \"Title\":, scroll(height = H):, tabs(bind = t): + tab \"Name\":, if / else, for"],
          ["基礎與表單", "heading, label, badge, code, spacer(h), separator, input, textarea, checkbox, select, radio, slider, progress, chart, button"],
          ["正式版元件", "menubar: / menu / item, contextmenu, table(headers, rows, height), canvas(width, height, cmds), shortcut \"Ctrl+S\" -> { ... }"],
          ["系統整合", "dialog.{openFile, saveFile, message}（無頭模擬 BRAITER_DIALOG_MOCK）、clipboard.{get, set}"],
        ],
      },
      {
        caption: "ext game 全部 2D / 3D / 資源 API",
        headers: ["模組", "方法"],
        rows: [
          ["draw.*（2D）", "clear, rect, roundRect, rectOutline, circle, circleOutline, ellipse, pixel, line, triangle, text, sprite, spriteRegion"],
          ["draw.*（3D / 融合）", "grid, plane, box, boxTextured, cube, pyramid, cylinder, cone, sphere, line3d, model, modelTextured, billboard, label3d, shadowEnable, shadowPlane"],
          ["camera.* / light.*", "camera.{set, lookAt, fov, projectX, projectY, projectVisible}；light.set(dx, dy, dz, ambient)"],
          ["texture.* / model.* / audio.*", "texture.{load, createChecker, width, height}；model.{load, vertexCount, triangleCount}；audio.{play, playBgm, stop, tone}"],
          ["hit.* / 輸入 / 舞台", "hit.{rect, circle, pointRect, pointCircle, box, sphere}；key.{down, pressed, released}；mouse.{x, y, down, clicked, rightDown}；stage.{width, height, fps, time, culledCount, drawnTriangles}"],
        ],
      },
    ],
  },
  {
    id: "ffi-pkg",
    num: "10",
    group: "生態與擴充",
    title: "模組系統、套件管理與原生 C FFI",
    summary: "使用 use / pub 組織多檔案模組、透過 braiter.toml / braiter.lock 管理套件（SHA-256 鎖定），並以 ext ffi 直接呼叫 .dll / .so 原生 C 函式。",
    goals: [
      "以 pub 控制模組可見度並使用別名匯入",
      "透過 braiter add / remove / install / pkg list 管理相依套件",
      "使用 ext ffi 呼叫系統動態函式庫",
    ],
    sections: [
      {
        heading: "模組匯入與套件管理",
        body: "模組內頂層宣告預設為私有，須標記 pub func / pub type / pub enum / pub const 才能跨檔案存取。braiter.toml 支援 path、git（含 tag）與 url（含 sha256 校驗），並鎖定於 braiter.lock。",
        codeLang: "powershell",
        code: `braiter add geo ./modules/geo.bag
braiter add math_extra https://github.com/user/math_extra.git --tag v1.0.0
braiter install
braiter pkg list
braiter remove math_extra`,
      },
      {
        heading: "原生 C FFI（ext ffi）",
        body: "<!DOCTYPE web> 禁止使用 ext ffi。原生目標支援直接載入系統 .dll / .so、解析符號、配置緩衝區並以型別簽章字串呼叫。記得 ffi.free(p) 後編譯器會自動阻擋 Use-After-Free。",
        code: `<!DOCTYPE app.windows>
ext ffi
var lib: num = ffi.open("kernel32.dll")
var fn_id: num = ffi.sym(lib, "GetTickCount")
var ticks: num = ffi.callNum(fn_id, "->u")
print("ticks = {ticks}")
ffi.close(lib)`,
      },
    ],
    tables: [
      {
        caption: "ext ffi 全部 API 與支援簽章",
        headers: ["項目", "說明"],
        rows: [
          ["ffi.open(path) / ffi.close(libId)", "載入動態函式庫（失敗回傳 0）與關閉"],
          ["ffi.sym(libId, name)", "解析匯出 C 函式符號"],
          ["ffi.callNum / callText / callVoid(fnId, sig, ...args)", "依簽章呼叫並回傳數值、文字或空值"],
          ["ffi.alloc(bytes) / writeText / readText / free", "配置 C 緩衝區、寫入/讀取字串與釋放"],
          ["支援簽章字串", "->i, ->u, ->d, ->v, ->s, i->i, ii->i, iii->i, iiii->i, d->d, dd->d, s->i, ss->i, p->i, s->s, i->v, s->v, ss->v"],
        ],
      },
    ],
  },
  {
    id: "selfhost",
    num: "11",
    group: "生態與擴充",
    title: "零 Rust 自舉、多後端與效能架構",
    summary: "解析 Braiter 編譯器前端、Cranelift JIT/AOT、LLVM 15+ IR、純 C99 後端、selfhost/ 3 階段不動點驗證與 NaN 安全最佳化旗標。",
    goals: [
      "理解 Stage 0 → Stage 1 → Stage 2 → Stage 3 自舉不動點流程",
      "正確選擇 --fast（保留 NaN 防護）與 --portable 編譯旗標",
    ],
    sections: [
      {
        heading: "原始碼目錄架構",
        body: "完整專案由 Rust 編譯器前端／多後端（src/）、統一執行期靜態庫（crates/braiter-rt/）、零 Rust 純 C99 單標頭執行期（runtime/）以及 100% 由 Braiter 自己寫成的自舉編譯器（selfhost/）組成。",
        codeLang: "powershell",
        code: `src/                   # Lexer, Parser, Checker(記憶體安全/NaN/A11y), Mono, Driver
  codegen/             # c99.rs, cranelift_jit.rs, cranelift_obj.rs, llvm_ir.rs, web.rs
  tools/               # lsp.rs, dap.rs, debug_vm.rs, formatter.rs, docgen.rs, test_runner.rs
crates/braiter-rt/       # 統一執行期（ARC, Concurrency, GUI, Game, SQLite, TLS, FFI）
runtime/               # braiter_c99_rt.h, braiter_http_rt.h, braiter_win32_gui.h, braiter_gl_game.h
selfhost/              # lexer.bag, codegen.bag, web_gen.bag, tools.bag, main.bag`,
      },
      {
        heading: "C99 最佳化不變量與 3 階段不動點",
        body: "C99 後端預設啟用 -O3 -std=c11 -march=native -flto（MSVC /O2 /GL /arch:AVX2）。--fast 會啟用 AVX2 向量化與迴圈展開，但嚴禁使用 -ffast-math 或 -ffinite-math-only，改用 -fno-math-errno -fno-trapping-math -fassociative-math -freciprocal-math -fno-signed-zeros -fno-finite-math-only -funroll-loops 以確保 x.NaN 安全不變量永久生效。",
        codeLang: "powershell",
        code: `powershell -ExecutionPolicy Bypass -File scripts\\bootstrap_verify.ps1
# 驗證 SHA256(dist/stage2.c) == SHA256(dist/stage3.c)
# 目前基準：38DB45E53E37564F28099580F613171F4883886371B5C846CA74F59E6DF2A128`,
      },
    ],
    tables: [
      {
        caption: "C99 執行期關鍵最佳化（runtime/braiter_c99_rt.h）",
        headers: ["元件", "設計"],
        rows: [
          ["ZgStr", "24-byte SSO 內聯短字串、256-slot Slab 池、ZG_FLAG_IMMORTAL / ASCII O(1) length、2-digit 查表 itoa"],
          ["ZgList / ZgBList", "節點與緩衝區複用池、單一無號邊界檢查、自動 byte-range 1-byte ZgBList 與 memset fill 融合、BCE __restrict 迴圈"],
          ["zg_list_sort / zg_blist_sort", "3 層 IEEE-754 Skip-Pass LSD Radix / Introsort 混合排序；ZgBList 走 256-bucket Counting Sort"],
          ["ZgMap / ZgSMap", "64-bit FNV-1a 開放定址法 Hash Table（2 的次方容量、tombstone 刪除、70% rehash）"],
          ["Checked Alloc / ARC", "zg_xmalloc/zg_xcalloc/zg_xrealloc_arr 防溢位與 OOM；單執行緒去 volatile，多執行緒自動切換原子指令"],
        ],
      },
    ],
  },
  {
    id: "cli",
    num: "12",
    group: "參考手冊",
    title: "CLI 指令、環境變數與開發工具速查",
    summary: "完整列出 braiter 與 braiter_selfhost 全部子指令、旗標、環境變數、單元測試斷言與 VS Code 擴充功能。",
    goals: [
      "快速查詢全部 CLI 指令、旗標與環境變數",
      "使用 braiter test / fmt / doc / lsp / dap 進行日常開發與除錯",
    ],
    sections: [
      {
        heading: "常用工作流指令",
        body: "所有開發工具皆內建於單一 braiter 執行檔中；零 Rust 環境則可使用 braiter_selfhost 執行 check / emit-c / build / run / fmt / doc / pkg list / lsp。",
        codeLang: "powershell",
        code: `braiter check [file.bag]
braiter run   [file.bag]
braiter build [file.bag|dir] [--backend c99] [--fast|--portable] [--debug] [--emit-ir] [--emit-c] [-o out]
braiter dev   <file.bag|dir> [--port 3000]
braiter test  [path]
braiter fmt   [path] [--check]
braiter doc   [path] [-o out.md]
braiter lsp
braiter dap`,
      },
      {
        heading: "內建單元測試斷言",
        body: "braiter test 會自動掃描目錄或檔案中的 func test_*() 函式並逐項回報 [PASS] / [FAIL]。",
        code: `<!DOCTYPE app.windows>
func test_math(): num {
    assert(1 + 1 == 2)
    assertEq(2 ** 8, 256)
    assertNe("a", "b")
    return 0
}`,
      },
    ],
    tables: [
      {
        caption: "braiter 全部子指令",
        headers: ["指令", "說明"],
        rows: [
          ["init [name]", "建立含 braiter.toml、main.bag、modules/、tests/ 的新專案骨架"],
          ["add / remove / install / pkg list", "管理相依套件並維護 braiter.lock（支援 path / git / url / sha256）"],
          ["check [file.bag]", "詞法、語法、型別、const、記憶體安全、NaN 與無障礙靜態檢查"],
          ["run [file.bag]", "Cranelift JIT 直接執行（免裝 GCC/LLVM）"],
          ["build [file.bag|dir]", "編譯原生 .exe、靜態 HTML 目錄、--emit-ir (.ll)、--emit-c (.c)、--debug (.pdb)、--backend c99 [--fast|--portable]"],
          ["dev <file.bag|dir> [--port N]", "啟動本機即時重載預覽伺服器"],
          ["test [path]", "執行所有 func test_*() 並搭配 assert / assertEq / assertNe"],
          ["fmt [path] [--check]", "自動排版（--check 僅檢查不改檔）"],
          ["doc [path] [-o out.md]", "自原始碼擷取公開 API 文件"],
          ["lsp / dap", "啟動 Language Server Protocol 與 Debug Adapter Protocol (stdio)"],
        ],
      },
      {
        caption: "環境變數與 VS Code 擴充（braiter-lang.braiter@1.0.0）",
        headers: ["變數 / 項目", "說明", "預設"],
        rows: [
          ["BRAITER_PORT", "覆寫 script 伺服器監聽埠號", "8080"],
          ["BRAITER_HEADLESS", "設為 1 以無頭模式執行 ext window / ext game", "未設定"],
          ["BRAITER_FONT", "指定中文字體檔（.ttf / .ttc）路徑", "自動偵測系統字體"],
          ["BRAITER_RT_LIB", "覆寫 AOT 連結用 braiter_rt.lib 路徑", "自動搜尋"],
          ["BRAITER_CC", "覆寫 braiter_selfhost 使用的 C99 編譯器", "gcc"],
          ["VS Code 插件", "editors/vscode/braiter-1.0.0.vsix（LSP 診斷／補全／跳轉／重命名、DAP F5 除錯、語境式高亮、24 組 Snippets）", "已內建"],
        ],
      },
    ],
  },
];

export function escapeHtml(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

const KW_SET = new Set([
  "var", "const", "list", "map", "func", "type", "enum", "extend", "pub",
  "use", "ext", "as", "if", "else", "match", "for", "in", "while", "loop",
  "break", "continue", "return", "and", "or", "not", "true", "false",
  "null", "undefined", "try", "catch", "finally", "throw", "async", "await",
  "spawn", "weak", "component", "computed", "watch", "on", "router", "route",
  "include", "slot", "before", "static", "window", "stage", "get", "post",
  "put", "patch", "delete", "any", "port", "cors", "title", "css", "lang",
]);

const TY_SET = new Set(["num", "int", "text", "bool", "NaN", "Channel", "Mutex", "Task", "Db"]);

export function highlightCode(code: string, lang: "zg" | "powershell" = "zg"): string {
  const normalized = code.replace(/\r\n/g, "\n");
  if (lang !== "zg") {
    return normalized
      .split("\n")
      .map((ln) => {
        const esc = escapeHtml(ln);
        return /^\s*#/.test(ln) ? `<span class="tok-cmt">${esc}</span>` : esc;
      })
      .join("\n");
  }

  return normalized
    .split("\n")
    .map((line) => {
      if (/^\s*<!DOCTYPE\s+[^>]+>/.test(line)) {
        return `<span class="tok-kw">${escapeHtml(line)}</span>`;
      }
      let buf = "";
      let i = 0;
      const len = line.length;
      while (i < len) {
        const ch = line[i];
        if (ch === "#") {
          buf += `<span class="tok-cmt">${escapeHtml(line.slice(i))}</span>`;
          break;
        }
        if (ch === '"' || ch === "'") {
          const q = ch;
          let j = i + 1;
          while (j < len) {
            if (line[j] === "\\" && j + 1 < len) {
              j += 2;
              continue;
            }
            if (line[j] === q) {
              j++;
              break;
            }
            j++;
          }
          const raw = line.slice(i, j);
          buf += `<span class="tok-str">${escapeHtml(raw)}</span>`;
          i = j;
          continue;
        }
        if (ch >= "0" && ch <= "9") {
          let j = i + 1;
          while (j < len && ((line[j] >= "0" && line[j] <= "9") || line[j] === ".")) {
            j++;
          }
          buf += `<span class="tok-num">${escapeHtml(line.slice(i, j))}</span>`;
          i = j;
          continue;
        }
        if ((ch >= "a" && ch <= "z") || (ch >= "A" && ch <= "Z") || ch === "_") {
          let j = i + 1;
          while (
            j < len &&
            ((line[j] >= "a" && line[j] <= "z") ||
              (line[j] >= "A" && line[j] <= "Z") ||
              (line[j] >= "0" && line[j] <= "9") ||
              line[j] === "_")
          ) {
            j++;
          }
          const word = line.slice(i, j);
          if (KW_SET.has(word)) {
            buf += `<span class="tok-kw">${escapeHtml(word)}</span>`;
          } else if (TY_SET.has(word)) {
            buf += `<span class="tok-ty">${escapeHtml(word)}</span>`;
          } else {
            buf += escapeHtml(word);
          }
          i = j;
          continue;
        }
        buf += escapeHtml(ch);
        i++;
      }
      return buf;
    })
    .join("\n");
}

export function buildSearchIndex(chapters: Chapter[], basePath: string): SearchItem[] {
  const items: SearchItem[] = [];
  for (const ch of chapters) {
    items.push({
      title: `${ch.num}. ${ch.title}`,
      summary: ch.summary,
      url: `${basePath}lessons/${ch.id}.html`,
      group: ch.group,
    });
  }
  return items;
}
