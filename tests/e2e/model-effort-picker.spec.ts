// E2E tests for the AI Model Picker, Effort Control, Per-Chat Persistence,
// Reasoning Summary privacy, Settings Defaults, and Banner consistency.
import { test, expect, open, MOD } from './fixtures';
import type { Page } from '@playwright/test';

const tree = (page: Page, title: string) =>
  page.locator('[role=tree][aria-label=Pages] .row', { hasText: title }).first();

const TINY_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAADklEQVQIW2NgQAX/GYgAAAD+AAH8o+q0AAAAAElFTkSuQmCC',
  'base64',
);

test.use({ viewport: { width: 1360, height: 840 } });

test('model picker, effort control, reasoning privacy, per-chat persistence, and defaults', async ({
  page,
}) => {
  await open(page);
  await tree(page, 'Getting started').click();
  await expect(page.locator('.titlebar')).toContainText('Getting started');

  // Open AI panel
  await page.getByRole('button', { name: 'AI assistant' }).click();
  await expect(page.locator('.ai-panel')).toHaveCount(1);

  await test.step('ModelBar fits 320px minimum width cleanly without wrapping or overflow across palettes', async () => {
    await page.waitForTimeout(300);
    const sep = page.getByRole('separator', { name: 'Resize AI panel' });
    const box = (await sep.boundingBox())!;
    // Drag right edge rightward to shrink right-docked panel down to 320px minimum.
    await page.mouse.move(box.x + box.width / 2, box.y + 200);
    await page.mouse.down();
    await page.mouse.move(box.x + 250, box.y + 200, { steps: 8 });
    await page.mouse.up();
    await page.waitForTimeout(150);

    const panelBox = (await page.locator('.ai-panel').boundingBox())!;
    expect(Math.round(panelBox.width)).toBe(320);

    for (const [theme, palette] of [
      ['light', 'paper'],
      ['dark', 'slate'],
      ['dark', 'default'],
    ] as const) {
      await page.evaluate(
        ([tMode, pal]) => {
          document.documentElement.dataset.theme = tMode;
          document.documentElement.dataset.palette = pal;
        },
        [theme, palette],
      );
      const geom = await page.evaluate(() => {
        const bar = document.querySelector('.model-bar') as HTMLElement | null;
        const mBtn = document.querySelector('.model-bar .model-btn') as HTMLElement | null;
        const eBtn = document.querySelector('.model-bar .effort-btn') as HTMLElement | null;
        if (!bar || !mBtn || !eBtn) return null;
        const mb = mBtn.getBoundingClientRect();
        const eb = eBtn.getBoundingClientRect();
        return {
          overflowX: bar.scrollWidth > bar.clientWidth + 1,
          sameRow: Math.abs(mb.top - eb.top) < 8,
          rightEdgeOk: eb.right <= bar.getBoundingClientRect().right + 2,
        };
      });
      expect(geom).toEqual({ overflowX: false, sameRow: true, rightEdgeOk: true });
    }

    // Double-click divider back to 400px for comfortable clicking.
    await sep.dblclick();
    await page.waitForTimeout(150);
  });

  await test.step('ModelPicker shortcut, inline Paste key, search, Pin/Recent, and offline fallback', async () => {
    // Open with Ctrl+Shift+M
    await page.keyboard.press(`${MOD}+Shift+KeyM`);
    const picker = page.locator('.picker-pop');
    await expect(picker).toBeVisible();

    // Unconfigured Anthropic section offers inline "Paste key" + "Add key"
    const antSec = picker.locator('.provider-section', { hasText: 'Anthropic (Claude)' });
    await antSec.getByRole('button', { name: 'Paste key' }).click();
    await antSec.getByPlaceholder('Paste key to save').fill('sk-ant-inline-9999');
    await antSec.getByRole('button', { name: 'Save' }).click();
    await expect(antSec.getByRole('button', { name: 'Paste key' })).toHaveCount(0);

    // Search filter & keyboard selection
    const search = picker.getByPlaceholder('Search models…');
    await search.fill('opus');
    await expect(picker.locator('[id="prov:anthropic:claude-opus-4-6"]')).toBeVisible();
    await search.press('ArrowDown');
    await search.press('Enter');
    await expect(picker).toHaveCount(0);
    await expect(page.locator('.model-bar .model-btn')).toContainText('Anthropic - Claude Opus 4.6');

    // Add OpenAI key inline and pin gpt-5
    await page.locator('.model-bar .model-btn').click();
    const oaiSec = picker.locator('.provider-section', { hasText: 'OpenAI' });
    await oaiSec.getByRole('button', { name: 'Paste key' }).click();
    await oaiSec.getByPlaceholder('Paste key to save').fill('sk-oai-test-4321');
    await oaiSec.getByRole('button', { name: 'Save' }).click();
    await expect(oaiSec.getByRole('button', { name: 'Paste key' })).toHaveCount(0);

    await oaiSec.locator('[id="prov:openai:gpt-5"]').locator('..').locator('.star-btn').click();
    await expect(picker.locator('[id="pinned:openai:gpt-5"]')).toBeVisible();
    await expect(picker.locator('[id="recent:anthropic:claude-opus-4-6"]')).toBeVisible();

    // Simulated offline fetch error preserves current model and renders group error
    await page.evaluate(() => localStorage.setItem('thoughtdesk.devmock.aiListError', 'openai'));
    await picker.getByRole('button', { name: 'Refresh' }).click();
    await expect(oaiSec.locator('.group-error')).toContainText('Could not refresh models');
    await expect(page.locator('.model-bar .model-btn')).toContainText('Anthropic - Claude Opus 4.6');
    await page.evaluate(() => localStorage.removeItem('thoughtdesk.devmock.aiListError'));

    await page.keyboard.press('Escape');
    await expect(picker).toHaveCount(0);
  });

  await test.step('Header vs setup-banner consistency and Settings #ai-provider-{id} deep link', async () => {
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:gemini:gemini-2.5-pro"]').click();
    await expect(page.locator('.model-bar .model-btn')).toContainText(/Gemini - .*2\.5[- ]Pro/i);

    // Gemini has no key yet -> setup banner names Google Gemini (matching header!) and deep-links to #ai-provider-gemini
    const banner = page.locator('.setup-banner');
    await expect(banner).toContainText('Google Gemini');
    await banner.getByRole('button', { name: 'Open AI Settings' }).click();

    const settingsModal = page.locator('.modal');
    await expect(settingsModal).toBeVisible();
    await expect(page.locator('#ai-provider-gemini')).toHaveClass(/deep-linked/);
    await page.keyboard.press('Escape');
    await expect(settingsModal).toHaveCount(0);
  });

  await test.step('Effort levels per model, disabled non-reasoning, Max cost warning, Ctrl+Shift+R cycle, and Vision warning', async () => {
    // Switch to Anthropic Opus 4.6 -> supports Low/Medium/High/Max
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:anthropic:claude-opus-4-6"]').click();

    const effortBtn = page.locator('.model-bar .effort-btn');
    await expect(effortBtn).toBeEnabled();
    await effortBtn.click();
    const ePop = page.locator('.effort-popover');
    await expect(ePop.getByRole('radio')).toHaveCount(5); // Auto, Low, Medium, High, Max
    await expect(ePop.getByRole('radio', { name: /^Max\b/ })).toContainText('High cost');
    await ePop.getByRole('radio', { name: /^Max\b/ }).click();
    await expect(effortBtn).toContainText('Max');

    // Cycle via Ctrl+Shift+R (wraps Max -> Auto)
    await page.keyboard.press(`${MOD}+Shift+KeyR`);
    await expect(effortBtn).toContainText('Auto');

    // Switch to OpenAI gpt-5 -> has Low/Medium/High (no Max)
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:gpt-5"]').click();
    await effortBtn.click();
    await expect(page.locator('.effort-popover').getByRole('radio')).toHaveCount(4);
    await expect(page.locator('.effort-popover').getByRole('radio', { name: /^Max\b/ })).toHaveCount(0);
    await page.keyboard.press('Escape');

    // Switch to OpenAI gpt-4o -> non-reasoning -> Effort control disabled
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:gpt-4o"]').click();
    await expect(effortBtn).toBeDisabled();

    // Attach image and switch to o1-mini (vision: false) -> vision warning and Send disabled
    await page.locator('.composer-box input[type="file"]').setInputFiles({
      name: 'diagram.png',
      mimeType: 'image/png',
      buffer: TINY_PNG,
    });
    await expect(page.locator('.attach-strip')).toHaveCount(1);

    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:o1-mini"]').click();
    await expect(page.locator('.setup-banner.warn')).toContainText('does not accept images');
    await expect(page.locator('.composer-box').getByRole('button', { name: 'Send' })).toBeDisabled();

    // Remove attachment -> warning clears
    await page.getByRole('button', { name: 'Remove attachment' }).click();
    await expect(page.locator('.setup-banner.warn')).toHaveCount(0);
  });

  await test.step('Reasoning summary streams cleanly and NEVER enters Add-to-note preview or editor', async () => {
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:anthropic:claude-opus-4-6"]').click();

    await page.locator('.model-bar .effort-btn').click();
    const ePop = page.locator('.model-bar .effort-popover');
    await ePop.getByRole('radio', { name: /^High\b/ }).click();

    await page.locator('.model-bar .effort-btn').click();
    await page.locator('.model-bar .effort-popover').getByRole('switch', { name: 'Show reasoning summary' }).click();
    await page.keyboard.press('Escape');

    const composer = page.locator('.composer-input');
    await composer.fill('Explain virtual memory latency');
    await composer.press('Enter');

    const assistantMsg = page.locator('.msg.assistant').first();
    await expect(assistantMsg.locator('.thinking-toggle')).toBeVisible();
    await expect(assistantMsg).toContainText('Study Notes Preview');

    // Expanding shows thought summary; collapsing keeps answer clean
    await assistantMsg.locator('.thinking-toggle').click();
    await expect(assistantMsg.locator('.thinking-body')).toContainText('Step 1: Verify internal derivation.');

    // Add to note must NEVER include reasoning summary
    await assistantMsg.getByRole('button', { name: 'Add to note' }).click();
    const insertDlg = page.getByRole('dialog', { name: 'Add to note' });
    await expect(insertDlg).toBeVisible();
    await expect(insertDlg).not.toContainText('Step 1: Verify internal derivation');
    await insertDlg.getByRole('button', { name: 'Insert' }).click();

    const editor = page.locator('.scroller .ProseMirror');
    await expect(editor).toContainText('Study Notes Preview');
    await expect(editor).not.toContainText('Step 1: Verify internal derivation');
  });

  await test.step('Mid-chat model switch shows divider, preserves neutral history, and persists per note across reload', async () => {
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:gpt-5"]').click();

    await page.locator('.model-bar .effort-btn').click();
    await page.locator('.model-bar .effort-popover').getByRole('radio', { name: /Low/ }).click();

    const composer = page.locator('.composer-input');
    await composer.fill('Now summarize in one table');
    await composer.press('Enter');

    await expect(page.locator('.msg.assistant')).toHaveCount(2);
    await expect(page.locator('.turn-divider')).toContainText(/Switched to OpenAI gpt-5 · Low/i);

    // Switch to another note ("Study plan") and set a different model there
    await tree(page, 'Study plan').click();
    await expect(page.locator('.titlebar')).toContainText('Study plan');
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:gpt-4o"]').click();
    await expect(page.locator('.model-bar .model-btn')).toContainText('OpenAI - gpt-4o');

    // Switch back to "Getting started" -> remembers OpenAI - GPT-5 + Effort Low
    await tree(page, 'Getting started').click();
    await expect(page.locator('.model-bar .model-btn')).toContainText('OpenAI - GPT-5');
    await expect(page.locator('.model-bar .effort-btn')).toContainText('Low');

    // Full reload retains per-note model/effort and thought process
    await open(page);
    await tree(page, 'Getting started').click();
    await expect(page.locator('.ai-panel')).toHaveCount(1);
    await expect(page.locator('.model-bar .model-btn')).toContainText('OpenAI - GPT-5');
    await expect(page.locator('.model-bar .effort-btn')).toContainText('Low');
    await expect(page.locator('.msg.assistant').first().locator('.thinking-toggle')).toBeVisible();
  });

  await test.step('Unsupported-effort graceful fallback & custom endpoint toggle + Settings Default for new chats', async () => {
    await page.getByRole('button', { name: 'AI settings', exact: true }).click();
    const customBlock = page.locator('#ai-provider-custom');
    await customBlock.getByRole('switch', { name: 'This endpoint accepts reasoning_effort' }).click();

    // Configure Settings -> Default for new chats
    await page.locator('.default-picker-wrap .default-model-btn').click();
    await page.locator('.default-picker-wrap .picker-pop [id="prov:anthropic:claude-sonnet-4-6"]').click();
    await expect(page.locator('.default-picker-wrap .default-model-btn')).toContainText(/Anthropic · (Claude Sonnet 4\.6|claude-sonnet-4-6)/i);

    const defaultEffortGroup = page.locator('.group-row', { hasText: 'Default effort & reasoning' });
    await defaultEffortGroup.locator('.effort-btn').click();
    await defaultEffortGroup.locator('.effort-popover').getByRole('radio', { name: /Medium/ }).click();
    await expect(defaultEffortGroup.locator('.effort-btn')).toContainText('Medium');
    await page.keyboard.press('Escape');
    await expect(page.locator('.modal')).toHaveCount(0);

    // New note inherits Default for new chats (Anthropic · Claude Sonnet 4.6, Medium)
    await page.keyboard.press(`${MOD}+n`);
    await page.waitForTimeout(300);
    await expect(page.locator('.model-bar .model-btn')).toContainText('Anthropic - Claude Sonnet 4.6');
    await expect(page.locator('.model-bar .effort-btn')).toContainText('Medium');

    // Test custom unsupported-effort fallback notice + automatic reset to Auto
    await page.locator('.model-bar .model-btn').click();
    const picker = page.locator('.picker-pop');
    await picker.getByLabel('API provider').selectOption('custom');
    await picker.getByLabel('Use custom model ID').fill('unsupported-effort-mock');
    await picker.getByRole('button', { name: 'Use', exact: true }).click();

    await page.locator('.model-bar .effort-btn').click();
    await page.locator('.model-bar .effort-popover').getByRole('radio', { name: /^High\b/ }).click();

    const composer = page.locator('.composer-input');
    await composer.fill('Probe unsupported effort fallback');
    await composer.press('Enter');

    await expect(page.locator('.toast')).toContainText("Effort isn't supported by this model; sent without it");
    await expect(page.locator('.model-bar .effort-btn')).toContainText('Auto');
  });
});

