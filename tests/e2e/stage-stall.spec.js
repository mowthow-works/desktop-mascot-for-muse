import { expect, test } from '@playwright/test';

test('停滞通知はクリックでだけ対象セッションの確認を依頼する', async ({ page }) => {
  await page.addInitScript(() => {
    window.stageNoticeCalls = [];
    window.__TAURI__ = {
      core: {
        invoke: async (command) => {
          window.stageNoticeCalls.push(command);
          return { next_action_text: 'この送信の画面確認は終了しました。' };
        },
      },
    };
  });
  await page.goto('/stage-stall.html');
  expect(await page.evaluate(() => window.stageNoticeCalls)).toEqual([]);
  const button = page.getByRole('button', { name: 'セッション画面を開く' });
  await button.click();
  await expect(button).toBeDisabled();
  await expect(page.getByText('この送信の画面確認は終了しました。')).toBeVisible();
  expect(await page.evaluate(() => window.stageNoticeCalls)).toEqual(['open_stage_stall_notice']);
});
