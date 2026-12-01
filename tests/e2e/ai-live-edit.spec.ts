import { test, expect, open, MOD } from './fixtures';
import type { Page } from '@playwright/test';

const tree = (page: Page, title: string) =>
  page.locator('[role=tree][aria-label=Pages] .row', { hasText: title }).first();

test.use({ viewport: { width: 1360, height: 860 } });

test('Parts A-D: NVIDIA custom key visibility, Web reply/image extraction & wrapped toasts, API & Web live note editing, and NotesDesk rebrand', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const prefsRaw = localStorage.getItem('thoughtdesk.prefs.v1');
    const prefs = prefsRaw ? JSON.parse(prefsRaw) : {};
    prefs.aiApiProvider = 'openai';
    prefs.aiDefaultChatProvider = 'anthropic';
    prefs.aiProviders = {
      ...(prefs.aiProviders ?? {}),
      anthropic: { enabled: false, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
      openai: { enabled: false, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
      gemini: { enabled: false, model: '', baseUrl: '', maxTokens: 2048, temperature: 0.3 },
      custom: {
        enabled: true,
        model: 'nvidia/nemotron-3.5-lightning-30b-a3b',
        baseUrl: 'https://integrate.api.nvidia.com/v1',
        maxTokens: 2048,
        temperature: 0.3,
        acceptsReasoningEffort: true,
      },
    };
    localStorage.setItem('thoughtdesk.prefs.v1', JSON.stringify(prefs));
    localStorage.setItem(
      'thoughtdesk.devmock.aiSecrets',
      JSON.stringify({
        anthropic: { configured: false, last4: null },
        openai: { configured: false, last4: null },
        gemini: { configured: false, last4: null },
        custom: { configured: true, last4: 'M-ED' },
      }),
    );
  });

  await open(page, '?mockWeb=1');

  await test.step('Part D: NotesDesk branding, window title, and logo', async () => {
    await expect(page).toHaveTitle(/NotesDesk/);
    await expect(page.locator('.sidebar .brand')).toContainText('NotesDesk');
    const logo = page.locator('.sidebar .brand img.logo');
    await expect(logo).toBeVisible();
    const box = await logo.boundingBox();
    expect(box && box.width >= 16 && box.height >= 16).toBeTruthy();
  });

  await tree(page, 'Getting started').click();
  await expect(page.locator('.titlebar')).toContainText('Getting started');

  await test.step('Part A: saved NVIDIA custom key auto-selects Custom without false OpenAI key banner', async () => {
    await page.getByRole('button', { name: 'AI assistant' }).click();
    await expect(page.locator('.ai-panel')).toHaveCount(1);

    await expect(page.locator('.setup-banner')).toHaveCount(0);
    await expect(page.locator('.model-bar')).toContainText('Custom');
    await expect(page.locator('.composer-input')).toBeEnabled();
    await page.locator('.composer-input').fill('Check custom provider readiness');
    await expect(page.locator('.send-btn')).toBeEnabled();
    await page.locator('.composer-input').fill('');
  });

  await test.step('Part C (API Review + Undo): Edit note -> Review -> Apply -> Undo restores doc', async () => {
    const prose = page.locator('.ProseMirror.prose').first();
    const initialText = await prose.innerText();

    await page.getByRole('radio', { name: 'Edit note' }).click();
    await page.getByRole('radio', { name: 'Review' }).click();
    await expect(page.locator('.edit-ctx-banner')).toContainText('Editing:');

    const box = page.locator('.composer-input');
    await box.fill('Clarify intro and add formula bullet');
    await box.press('Enter');

    const card = page.getByTestId('ai-edit-card').first();
    await expect(card).toBeVisible({ timeout: 10000 });
    await expect(card).toContainText('Update intro and append summary bullet');

    // Before clicking Apply, inline preview widgets appear while committed doc block stays untouched.
    await expect(prose.locator('.ai-edit-insert-widget')).toHaveCount(2);
    await expect(prose).toContainText('This is the browser preview with an in-memory backend.');

    await card.getByRole('button', { name: /^Apply/ }).click();
    await expect(prose.locator('.ai-edit-insert-widget')).toHaveCount(0);
    await expect(prose).toContainText('Updated by AI Edit');
    await expect(prose).toContainText('Key takeaway verified with');

    await card.getByRole('button', { name: 'Undo' }).click();
    await expect(prose).not.toContainText('Updated by AI Edit');
    await expect(prose).toContainText('This is the browser preview with an in-memory backend.');
    void initialText;
  });

  await test.step('Part C (API Live + Undo all): Live streaming edit applies and reverts cleanly', async () => {
    const prose = page.locator('.ProseMirror.prose').first();

    await page.getByRole('radio', { name: 'Live' }).click();
    const box = page.locator('.composer-input');
    await box.fill('Update live now');
    await box.press('Enter');

    const banner = page.locator('.edit-undo-banner');
    await expect(banner).toBeVisible({ timeout: 10000 });
    await expect(prose).toContainText('Updated by AI Edit');

    await banner.getByRole('button', { name: 'Undo all' }).click();
    await expect(prose).not.toContainText('Updated by AI Edit');
    await expect(page.locator('.edit-undo-banner')).toHaveCount(0);
  });

  await test.step('Part B & Web Edit: Add last reply, multi-image Add image chooser, wrapped toast, and Web Review Apply edit', async () => {
    const png1 =
      'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAADklEQVQIW2NgQAX/GYgAAAD+AAH8o+q0AAAAAElFTkSuQmCC';

    await page.evaluate((imgUrl) => {
      localStorage.setItem(
        'thoughtdesk.devmock.ai_web_extract_last_reply',
        JSON.stringify({
          provider: 'chatgpt',
          ok: true,
          errorCode: null,
          markdown: '## Extracted SPI\n\n$$\nV = I R\n$$',
          images: [],
          diagnostics: null,
        }),
      );
      localStorage.setItem(
        'thoughtdesk.devmock.ai_web_collect_reply_images',
        JSON.stringify({
          provider: 'chatgpt',
          ok: true,
          errorCode: null,
          markdown: '',
          images: [
            { src: imgUrl, alt: 'First wave', dataUrl: imgUrl, mime: 'image/png', rect: null },
            { src: imgUrl, alt: 'Second wave', dataUrl: imgUrl, mime: 'image/png', rect: null },
          ],
          diagnostics: null,
        }),
      );
    }, png1);

    await page.locator('.ai-panel').getByRole('radio', { name: 'ChatGPT' }).click();
    await expect(page.locator('.web-toolbar')).toBeVisible();

    // Add last reply -> opens Add to note popover with math preview
    await page.getByRole('button', { name: 'Add last reply' }).click();
    const dlg = page.getByRole('dialog');
    await expect(dlg).toBeVisible();
    await expect(dlg).toContainText('From ChatGPT');
    await expect(dlg).toContainText('Extracted SPI');
    await dlg.getByRole('button', { name: 'Cancel' }).last().click();

    // Add image -> opens multi-image chooser with Select all / Clear
    await page.getByRole('button', { name: 'Add image' }).click();
    await expect(dlg).toBeVisible();
    await expect(dlg).toContainText('(2/2)');
    await dlg.getByRole('button', { name: 'Clear' }).click();
    await expect(dlg).toContainText('(0/2)');
    await dlg.getByRole('button', { name: 'Select all' }).click();
    await expect(dlg).toContainText('(2/2)');
    await dlg.getByRole('button', { name: 'Cancel' }).last().click();

    // Error toast wraps cleanly without single-line nowrap clipping
    await page.evaluate(() => {
      localStorage.setItem(
        'thoughtdesk.devmock.ai_web_extract_last_reply',
        JSON.stringify({
          provider: 'chatgpt',
          ok: false,
          errorCode: 'still_streaming',
          markdown: '',
          images: [],
          diagnostics: null,
        }),
      );
    });
    await page.getByRole('button', { name: 'Add last reply' }).click();
    const toastMsg = page.locator('.toast .msg').first();
    await expect(toastMsg).toBeVisible();
    await expect(toastMsg).toContainText(/still generating/i);
    const whiteSpace = await toastMsg.evaluate((el) => getComputedStyle(el).whiteSpace);
    expect(whiteSpace).toBe('normal');

    // Web td-edit event always opens Review card and NEVER auto-applies
    const prose = page.locator('.ProseMirror.prose').first();
    await page.evaluate(() => {
      window.dispatchEvent(
        new CustomEvent('td:mock-web-apply-edit', {
          detail: {
            provider: 'chatgpt',
            buttonId: 'td_edit_1',
            raw: JSON.stringify({
              summary: 'Web review edit',
              ops: [{ op: 'append', markdown: 'Web appended note line' }],
            }),
          },
        }),
      );
    });
    const webEditOverlay = page.locator('.web-edit-overlay');
    await expect(webEditOverlay).toBeVisible();
    await expect(prose.locator('.ai-edit-insert-widget')).toHaveCount(1);
    await expect(prose.locator('p', { hasText: 'Web appended note line' })).toHaveCount(0);
    await webEditOverlay.getByRole('button', { name: /^Apply/ }).click();
    await expect(prose.locator('.ai-edit-insert-widget')).toHaveCount(0);
    await expect(prose.locator('p', { hasText: 'Web appended note line' })).toHaveCount(1);
    await webEditOverlay.getByRole('button', { name: 'Undo' }).click();
    await expect(prose.locator('p', { hasText: 'Web appended note line' })).toHaveCount(0);
  });

  // Suppress unused import lint on MOD
  expect(MOD).toBeTruthy();
});
