import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

const TARGET_DIRS = [
  path.join(repoRoot, 'src-tauri', 'src'),
  path.join(repoRoot, 'src'),
];

const TARGET_EXTENSIONS = new Set(['.rs', '.js', '.html']);

function collectProductionFiles(dir) {
  const results = [];
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectProductionFiles(full));
    } else if (entry.isFile() && TARGET_EXTENSIONS.has(path.extname(entry.name).toLowerCase())) {
      results.push(full);
    }
  }
  return results;
}

/**
 * コメント行・ブロックコメント・明示的な safety-guardrail-ignore 行を除外した
 * 実コード行（行番号付き）を抽出する。
 * Rust ファイル内の `#[cfg(test)] mod tests` 以降は単体テストコードのため対象外とする。
 */
function extractExecutableLines(filePath, content) {
  const ext = path.extname(filePath).toLowerCase();
  let source = content;
  if (ext === '.rs') {
    const cfgTestIdx = source.indexOf('#[cfg(test)]');
    if (cfgTestIdx !== -1) {
      source = source.slice(0, cfgTestIdx);
    }
  }

  const lines = source.split(/\r?\n/);
  const out = [];
  let inBlockComment = false;
  let inHtmlComment = false;

  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i];
    if (raw.includes('safety-guardrail-ignore')) continue;

    let line = raw;
    if (inBlockComment) {
      const endIdx = line.indexOf('*/');
      if (endIdx === -1) continue;
      line = line.slice(endIdx + 2);
      inBlockComment = false;
    }
    if (inHtmlComment) {
      const endIdx = line.indexOf('-->');
      if (endIdx === -1) continue;
      line = line.slice(endIdx + 3);
      inHtmlComment = false;
    }

    // 同一行内の /* ... */ や <!-- ... --> を除去
    line = line.replace(/\/\*[\s\S]*?\*\//g, '');
    line = line.replace(/<!--[\s\S]*?-->/g, '');

    const blockStart = line.indexOf('/*');
    if (blockStart !== -1) {
      line = line.slice(0, blockStart);
      inBlockComment = true;
    }
    const htmlStart = line.indexOf('<!--');
    if (htmlStart !== -1) {
      line = line.slice(0, htmlStart);
      inHtmlComment = true;
    }

    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed.startsWith('//') || trimmed.startsWith('*')) continue;

    // 末尾の行コメントを除去（URL の http:// 等を壊さないよう空白後の // のみ対象）
    const cleaned = line.replace(/(^|\s)\/\/.*$/, '$1');
    if (cleaned.trim()) {
      out.push({ lineNo: i + 1, text: cleaned });
    }
  }
  return out;
}

const FORBIDDEN_PATTERNS = [
  {
    name: 'WebView User-Agent 固定・上書き (.user_agent()',
    regex: /\.user_agent\s*\(/,
  },
  {
    name: 'navigator.webdriver 参照・改ざん',
    regex: /\bnavigator\s*\.\s*webdriver\b/,
  },
  {
    name: 'Object.defineProperty(navigator, ...) によるブラウザ指紋改ざん',
    regex: /Object\.defineProperty\s*\(\s*navigator\b/,
  },
  {
    name: 'Sec-CH-* Client Hints 偽装',
    regex: /Sec-CH-/i,
  },
  {
    name: 'ChromeDriver / 自動化検知回避トークン (cdc_)',
    regex: /\bcdc_[a-zA-Z0-9_]*\b/,
  },
  {
    name: 'navigator.languages / plugins / mimeTypes 改ざん',
    regex: /\bnavigator\s*\.\s*(?:languages|plugins|mimeTypes)\b/,
  },
];

describe('Static Account-Safety Guardrails (No UA Spoofing / No Stealth Tampering)', () => {
  const productionFiles = TARGET_DIRS.flatMap((dir) => collectProductionFiles(dir));

  it('監査対象のプロダクションソースファイルが検出されること', () => {
    expect(productionFiles.length).toBeGreaterThan(5);
  });

  it('プロダクション実コードに UA 固定・ブラウザ指紋改ざん・ステルス回避コードが含まれないこと', () => {
    const violations = [];

    for (const filePath of productionFiles) {
      const content = fs.readFileSync(filePath, 'utf-8');
      const lines = extractExecutableLines(filePath, content);
      const relPath = path.relative(repoRoot, filePath).replace(/\\/g, '/');

      for (const { lineNo, text } of lines) {
        for (const rule of FORBIDDEN_PATTERNS) {
          if (rule.regex.test(text)) {
            violations.push(`${relPath}:${lineNo} [${rule.name}] -> ${text.trim()}`);
          }
        }
      }
    }

    expect(violations).toEqual([]);
  });
});
