import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');

function readRepoFile(relPath) {
  return fs.readFileSync(path.join(repoRoot, relPath), 'utf-8');
}

function loadPartPromptGenerator() {
  const src = readRepoFile('src/settings.js');
  const startIdx = src.indexOf('function isEyePartTarget(');
  const endIdx = src.indexOf('function loadImageElement(');
  if (startIdx < 0 || endIdx <= startIdx) {
    throw new Error('Failed to locate getPartPromptText in src/settings.js');
  }
  const snippet = `${src.slice(startIdx, endIdx)}\nmodule.exports = { isEyePartTarget, getPartPromptText };`;
  const sandbox = { module: { exports: {} } };
  vm.runInNewContext(snippet, sandbox);
  return sandbox.module.exports;
}

describe('Documentation & Version Sync Checks', () => {
  const pkg = JSON.parse(readRepoFile('package.json'));
  const tauriConf = JSON.parse(readRepoFile('src-tauri/tauri.conf.json'));
  const cargoToml = readRepoFile('src-tauri/Cargo.toml');
  const readme = readRepoFile('README.md');
  const spec = readRepoFile('docs/SPEC.md');

  it('package.json / tauri.conf.json / Cargo.toml のバージョンが一致していること', () => {
    const cargoVersionMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
    expect(cargoVersionMatch).not.toBeNull();
    expect(tauriConf.version).toBe(pkg.version);
    expect(cargoVersionMatch[1]).toBe(pkg.version);
  });

  it('README.md のバージョンバッジが現在のアプリバージョンと一致していること', () => {
    expect(readme).toContain(`version-v${pkg.version}-blue.svg`);
  });

  it('docs/SPEC.md のバージョンと機能の対応表に現在のバージョンが含まれていること', () => {
    expect(spec).toContain(`| v${pkg.version} |`);
  });
});

describe('Issue #99: Nanobanana 3 リップシンク専用プロンプト整合性チェック', () => {
  const { getPartPromptText } = loadPartPromptGenerator();
  const lipsyncGuide = readRepoFile('docs/LIPSYNC_GUIDE.md').replace(/\r\n/g, '\n');
  const customizeDoc = readRepoFile('docs/CUSTOMIZE.md').replace(/\r\n/g, '\n');
  const readme = readRepoFile('README.md');
  const allTargets = [
    'mouth_small.png',
    'mouth_mid.png',
    'mouth_open.png',
    'eye_half.png',
    'eye_close.png',
  ];

  it('全 5 パーツの専用プロンプトに Nanobanana 3 向け座標固定・透過切り出し前提・単一出力制約が含まれ、プレースホルダーを含まないこと', () => {
    const prompts = new Map();
    for (const target of allTargets) {
      const prompt = getPartPromptText(target);
      prompts.set(target, prompt);
      expect(prompt.startsWith('添付したキャラクター画像を編集して、')).toBe(true);
      expect(prompt).toContain('透過パーツとして切り出して元画像に重ねるため、変更範囲の外側はピクセル単位で元画像と完全一致させてください。');
      expect(prompt).toContain('画像サイズ・アスペクト比・画角は元のまま変えず、拡大縮小・回転・トリミング・再フレーミングはしないでください。');
      expect(prompt).toContain('文字・枠線・エフェクト・比較画像・グリッドは追加せず、編集後の画像を1枚だけ出力してください。');
      expect(prompt).not.toMatch(/[\[\]{}<>]/);
    }

    // 5 パーツそれぞれが一意の文面になっていること
    expect(new Set(prompts.values()).size).toBe(5);

    // 口 3 種の段階差別化とあご固定
    expect(prompts.get('mouth_small.png')).toContain('小さく開けた形（い）');
    expect(prompts.get('mouth_small.png')).toContain('あごのラインは動かさないでください');
    expect(prompts.get('mouth_mid.png')).toContain('中くらいに開けた形（え・お）');
    expect(prompts.get('mouth_mid.png')).toContain('あごのラインは下げないでください');
    expect(prompts.get('mouth_open.png')).toContain('大きく開けた形（あ）');
    expect(prompts.get('mouth_open.png')).toContain('あごのラインや頬の輪郭は下げず');

    // 目 2 種の表情崩れ防止と眉・目元以外ロック
    expect(prompts.get('eye_half.png')).toContain('自然な半開き（まばたきの途中）');
    expect(prompts.get('eye_half.png')).toContain('ジト目や不機嫌・眠そうな表情にせず');
    expect(prompts.get('eye_half.png')).not.toContain('少し眠そうな目');
    expect(prompts.get('eye_close.png')).toContain('自然なまばたきの穏やかな閉じ目');
    expect(prompts.get('eye_close.png')).toContain('「＞＜」のように強くつむる目や大笑いする目にはしないでください');
  });

  it('src/settings.js の 5 種専用プロンプト全文が docs/LIPSYNC_GUIDE.md と完全一致し、docs/CUSTOMIZE.md・README.md にも反映されていること', () => {
    for (const target of allTargets) {
      const prompt = getPartPromptText(target);
      expect(lipsyncGuide).toContain(`\`\`\`text\n${prompt}\n\`\`\``);
    }
    expect(customizeDoc).toContain(`\`\`\`text\n${getPartPromptText('mouth_small.png')}\n\`\`\``);
    expect(lipsyncGuide).toContain('Nanobanana 3');
    expect(customizeDoc).toContain('Nanobanana 3');
    expect(readme).toContain('Nanobanana 3');
  });
});
