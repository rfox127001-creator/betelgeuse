<p align="center">
  <img src="assets/betelgeuse.svg" width="96" height="96" alt="Betelgeuse icon" />
</p>

# Betelgeuse

**Betelgeuse** is a fast, lightweight, zero-browser **native Rust PDF & EPUB reader** built for **sensitive eyes**, deep technical reading, and **bilingual English ↔ Persian study**.

No Electron. No WebView. No Node.js. Just a single native Rust binary (`eframe`/`egui` + Poppler + embedded Noto Sans & Vazirmatn fonts).

---

## Highlights

- **Eye-Care Suite (20 Themes + 7 Sensitive-Eye Presets):**
  - Matte Sage, Warm Kindle Paper, Matte E-Ink Gray, Velvet Dark (Zero Halation), Gruvbox Warm Dark, Solarized Deep Teal, Mocha Velvet, Graphite Ink, Midnight Pine, Indigo Night, Candlelight (No Blue), Original Colors, and more.
  - **Auto Best View (Smart Detect):** Reads your Linux laptop's screen backlight (`/sys/class/backlight`), local time of day, and the current PDF page's scan/vector histogram to pick the gentlest, sharpest reading view automatically.
  - Live **Brightness**, **Blue-Light Warmth Shield**, **Dark-Room Dimmer**, **Text Contrast**, **Ink Boldness**, **Smooth Print / Scan Sharpen**, **Calm Colors**, **Auto-Crop Margins**, **Reading Ruler**, **Focus Spotlight**, **20-20-20 Eye-Rest Timer**, and **Automatic Day/Night Schedule**.
- **Razor-Sharp Rendering & True Multiply Highlights:**
  - Full HiDPI Poppler FreeType rendering with GPU trilinear mipmapping.
  - Smooth continuous scrolling, Single Page, and Two-Page side-by-side spreads, plus `Ctrl + Wheel` zoom and middle-click / `Space + Drag` panning.
  - Direct click-drag PDF text selection, `Ctrl+C` copy, clickable internal cross-references (`Alt+Left` / `Alt+Right` jump history), and **true Multiply highlight blending** (black text stays 100% jet-black under highlights; dark themes preserve bright ink).
- **Reflowable Native EPUB Support:**
  - Pure-Rust ZIP + XHTML chapter parsing with adjustable typography, wrapped code blocks, TOC hierarchy, highlights, and bookmarks.
- **Built-In Persian RTL Translation & Study Workspace:**
  - Pure-Rust Persian contextual shaper and RTL BiDi renderer with embedded **Vazirmatn** font.
  - **Bilingual view** with a draggable divider and a saved choice of which side shows Persian.
  - Works with any AI server that has the OpenAI chat API: Ollama, LM Studio, llama.cpp, vLLM and Jan on your computer or home network, or Gemini, OpenRouter, Groq, DeepSeek, Mistral, OpenAI and Claude over the internet.
  - **LibreTranslate** works offline without an AI model. Betelgeuse starts it when needed, repairs broken PDF lines, and keeps code unchanged.
  - **Small offline AI model** (optional): choose a translation model file and Betelgeuse starts and stops it by itself. No internet, account or AI program is needed.
  - **Translate whole book** runs in the background, saves every page, and continues where it stopped. An editable glossary keeps terms the same in the whole book.
  - Instant offline EN → FA CS glossary, **One-Click Vocabulary Saver** with **Anki (`.tsv`)** & Markdown export, **Scanned PDF OCR** (`tesseract` or vision AI), and offline **Read Aloud TTS** (`piper` / `spd-say` / `espeak-ng`).
- **Multi-Book Tabs, Bookshelf & Full Study Backup:**
  - Open multiple PDF/EPUB books in tabs with automatic session restore, cover-preview Bookshelf library, and one-click JSON backup & restore of bookmarks, highlights, notes, notebooks, translations, and vocabulary.

## Study Notebook

Open **Study → Notebook** (or **Tools → Study → Notebook** in a small window). Drag the panel edge to resize it. Each book has its own notebook, and the panel stays open as you turn pages.

- New highlights are added by default. Turn off **Add highlights automatically** to keep future highlights out of the notebook. You can add earlier highlights when first offered.
- Choose **Add to notebook** on a text selection or in the translation controls. For a picture, right-click an EPUB image or a figure in the PDF translation pane. On a PDF you can also use **Tools → Add figure to notebook**, without running translation.
- Write under any block, or use **+ Text**. Use `# ` for headings, `- ` for lists, and `**bold**`. **Preview writing** is in the block menu, along with move and remove actions. Click a page or chapter number to return to the source.
- Paragraphs follow their first strong letter. Click **Auto** to force **RTL** or **LTR** for that block. **Shift+Space** inserts a Persian half-space. Text is saved and copied in logical order.
- **Export** writes HTML, Markdown, or Word to a folder you choose. HTML embeds the pictures and prints to PDF from a browser. Markdown embeds pictures as data URLs, which some Markdown viewers block.

---

## Requirements (Linux, Windows & macOS)

- **Poppler** supplies the PDF tools (`pdfinfo`, `pdftoppm`, `pdftotext`, `pdftohtml`). EPUB reading works without external tools.
  - **Linux:** `sudo apt install poppler-utils` / `sudo dnf install poppler-utils`
  - **macOS:** `brew install poppler`
  - **Windows source builds and older releases:** Install Poppler for Windows (`winget install oschwartz10612.Poppler` or add its `bin/` folder to `PATH`)
- **To build from source:** Rust & Cargo (`rustc`, `cargo`)
- **Optional:**
  - `tesseract` for local scanned-PDF OCR
  - `espeak-ng`, `speech-dispatcher` (`spd-say`), or `piper` for Read Aloud on Linux. Windows uses its built-in English voice; Persian needs `espeak-ng`
  - LibreTranslate, an AI server, or a small model file with `llama-server` for translation

No dedicated GPU is required — works on integrated Intel/AMD graphics, Apple Silicon, or software OpenGL (`LIBGL_ALWAYS_SOFTWARE=1`).

---

## Run on Windows

Run `betelgeuse-windows-x86_64-setup.exe` from the release. The installer includes the reader, PDF tools, and their runtime libraries. Open Betelgeuse from the Start menu and choose a PDF or EPUB. Installation works offline with a standard user account.

For a portable copy, extract the entire `betelgeuse-windows-x86_64.zip` and open `betelgeuse.exe`.

To run from a source checkout in PowerShell, install Rust and the PDF tools listed above, then run `cargo run --release --locked`.

## Run on Linux

Extract `betelgeuse-linux-x86_64.tar.gz` and run `./install.sh` inside the folder. It installs the ready-made program for your user; Rust is not needed. PDF files also need Poppler (see above).

## Set Up Translation

Betelgeuse never downloads anything by itself. The translation model and the Persian voice each have a button that shows the size first. You can stop either download and continue it later, or never use it.

Open **Study → AI Setup** (in a narrow window, Study is in the **Tools** menu).

1. **An AI on this computer:** start Ollama or LM Studio and press **Find AI on this computer**.
2. **An AI on your home network:** open **Address, key and model**, type the address, such as `http://server-name:8080`, then press **Load Models**. A translation model such as Hy-MT works paragraph by paragraph there too.
3. **An internet service:** choose it from the list and enter your API key. The page text is sent to that service, and the service can charge for it.
4. **LibreTranslate:** install it once with `pip install libretranslate`.
5. **Built-in:** translates inside Betelgeuse, with nothing to install or start. A new installation begins with this choice.
   - It needs its English–Persian model once. Press **Download the model** (124 MB). A stopped or lost download continues where it was.
   - Without internet, download [the model package](https://argos-net.com/v1/translate-en_fa-1_5.argosmodel) on another computer, bring it on a memory stick, and press **Choose a downloaded file**. If LibreTranslate already has the model, Betelgeuse uses that copy.
   - For better Persian, choose a model file and `llama-server` as described below. The background checkbox is on by default. When both files are ready, Betelgeuse prepares quick translations of the current page and the next two, then improves them with the small model. This also works for EPUB chapters.
   - Changing pages or closing the book stops background work after the paragraphs already in progress. Only saved built-in translations are upgraded. Selected text is separate.
6. **A small AI model without internet:** choose **Small AI model (offline, from a file)**.
   - You need a translation model in the GGUF format that knows English and Persian, for example Hy-MT3-1.8B. Models are not part of Betelgeuse and have their own licenses. Betelgeuse lists the Hy-MT files it finds in `models`, `Downloads` and the folders of Hugging Face, LM Studio and Unsloth; press one to choose it. For another file, press **Choose model…**.
   - Download [llama.cpp](https://github.com/ggml-org/llama.cpp/releases) for your system, unpack it, and choose the file `llama-server`. If it is in your `PATH`, Betelgeuse uses it. If it is only in `Downloads` or `llama.cpp` in your home folder, Betelgeuse shows where it is, and you decide with **Use it**.
   - Each paragraph appears as soon as it is ready. The work starts with the paragraph at the top of your screen and follows you when you scroll. Paragraphs that are ready stay in memory until you close Betelgeuse, so turning pages does not lose them.
   - No graphics card is needed. The model works at low priority and uses half the logical CPUs. If you have a separate graphics card with room for the whole model, Betelgeuse uses it, and returns to the CPU if the card fails. You can turn this off.
   - A smaller file is faster but less exact. In our test with 16 paragraphs, two AI judges gave the 1.9 GB file about 7.1 of 10, the 1.5 GB file 6.9 and the 1.1 GB file 6.6.
   - A 2 GB model needs about 2 GB of free memory. It closes 5 minutes after the last page.

You can read books without setting up translation. The built-in translator and the small offline model check new translations for missing numbers, code and sentences, unexpected characters and repeated text. The built-in translator retries only the affected sentence if a check fails or a protected word disappears. The small model tries a passage once more if a check fails or it misses at least two glossary terms. It keeps the better result. These checks leave saved pages alone.

In **AI Setup → Glossary**, enter one translation per line, such as `container = کانتینر`. Entries before the first section apply to every book. Use `[rust]`, `[linux]`, or `[math]` to group terms by topic. Betelgeuse looks for a topic in the title, then the filename, then the page or chapter. For example, `Calculus` selects the maths terms, including `derivative = مشتق`. If you edited your glossary, your entries stay as you saved them.

Press **Test Translation** to check your choice. The API key is stored in Betelgeuse's settings file on your computer and is left out of backups.

Press **Translate** in the toolbar to see the page in Persian beside the original. To translate a whole book, press **Translate whole book**. If you change to a better engine later, tick **Replace translations made by another engine**.

### Read the two versions together

The original opens on the left. Choose **Swap sides** to put Persian on the left. Drag the divider to change the widths. Double-click it to make them equal again.

In an EPUB, scroll over either side. Each heading, paragraph, list item, quote, code block and picture starts at the same height on both sides. Use the reader’s text size and line spacing controls for both columns. Code stays in its original language. While a chapter is being translated, the Persian side shows the original in a quieter colour. Open **Persian** above the columns for translation controls.

The reader loads visible PNG and JPEG pictures from the book, including those inside SVG wrappers. Pictures shrink to fit. Missing or unsupported pictures show their alternative text. Captions stay in reading order. Older translations open as plain text if the paragraph breaks or code do not match the chapter.

EPUBs show common formulas as text, for example `x²`, `xₙ`, and `dy/dx`. Long or multi-line formulas get their own left-to-right block. Recognized formulas are kept out of the translation engine. If it loses their place, the reader keeps the source text instead of showing a changed formula.

For a PDF with selectable text, the Persian side follows the current page. On pages with clear gutters and running text on both sides, the reader translates one column at a time. Spanning headings and figures separate the groups of columns. On other pages, it keeps Poppler’s text. Search and highlight positions do not move, and saved translations are not rewritten.

The PDF reader looks for drawings and photos near figure captions and in gaps between lines. It keeps a column-width slice where the layout is clear, or a wider slice where needed. In a recognized maths book, it also shows isolated equations as page images because PDF text extraction can flatten them. Unusual layouts can still include nearby text or miss material. If paragraph counts differ, pictures appear above the translation. The two PDF panes scroll independently.

For a scanned PDF, use **Run OCR**, then translate the recognized text. When the scan has no selectable words, the Persian side keeps the original page image as well as the text.

### Preview without opening a window

Run this from the project folder with a local book path and a 1-based chapter or page number.

```sh
READER_BOOK="book.epub" READER_PAGE=2 READER_PNG="target/preview.png" \
  CARGO_NET_OFFLINE=true cargo test -j 3 spread_preview -- --ignored
```

The preview uses the original text on both sides unless you set `READER_TEXT` to a UTF-8 file with the Persian text for that page. For EPUB, separate paragraphs with a blank line, include code exactly as printed and omit image descriptions and decorative dividers. The preview uses a simple software renderer. It does not start a translator or read your saved settings.

## Listen to a Book in Persian

Press **Listen** in the toolbar. Betelgeuse translates the page if needed, reads it aloud, and prepares the next page meanwhile. It continues until you press **Stop**. Code is skipped.

The first time, it asks to download a Persian voice (about 90 MB). After that it works offline on Linux and Windows.

**Listen to original** in the Tools menu reads the text in the language of the book.

The voice is `fa_IR-reza_ibrahim` (CC0) from [Piper voices](https://huggingface.co/rhasspy/piper-voices). You can put another `fa_*.onnx` voice and its `.json` file in the `voices` folder beside Betelgeuse's `state.json`.

## Build & Install

```bash
# Run tests
cargo test

# Build optimized release binary
cargo build --release

# The same with the built-in translator (needs CMake and a C++ compiler)
cargo build --release --features built-in-translator

# Linux only: install ~/.local/bin/betelgeuse and desktop launcher ("Open With -> Betelgeuse")
# It includes the built-in translator when CMake and a C++ compiler are installed.
./install.sh
```

Launch from terminal:

```bash
betelgeuse /path/to/book.pdf
betelgeuse /path/to/book.epub
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `j` / `k` | Smooth scroll down / up |
| `Space` / `Shift+Space` | Page down / up |
| `g` / `Shift+G` | First page / last page |
| `Left` / `Right` / `PgUp` / `PgDn` | Previous / next page or chapter |
| `Alt+Left` / `Alt+Right` | Jump history back / forward |
| `Ctrl+Scroll` / `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / Fit Width |
| `Middle-Drag` or `Space+Drag` | Pan zoomed page |
| `Ctrl+F` or `/` | Find in book |
| `Ctrl+B` | Toggle Contents / Thumbnails / Bookmarks sidebar |
| `D` | Toggle Day / Night Eye-Care preset |
| `Z` | Toggle distraction-free Zen mode |
| `F` | Toggle Fullscreen |
| `Ctrl+Tab` / `Ctrl+W` | Switch / close book tabs |
| `Ctrl+C` | Copy selected PDF/EPUB text |

---

## License

MIT License — see [LICENSE](LICENSE). Embedded Noto Sans and Vazirmatn fonts are licensed under the SIL Open Font License 1.1 (`assets/fonts/OFL-NOTICE.txt`).
