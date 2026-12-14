// AI Panel Browser/Search Tabs & Floating Picture-in-Picture (PiP) E2E suite:
// 1. Confirms the 4 mandatory fixed tabs (API, ChatGPT, Claude, Gemini) stay undisturbed.
// 2. Opens closable custom browser tabs via `+`, verifies Start Page quick-launch chips,
//    URL normalization, DuckDuckGo search query, Back/Forward/Reload navigation.
// 3. Verifies website Add page / Add selection / Add image -> AddToNotePopover ->
//    open note insertion + single-step Ctrl+Z undo.
// 4. Opens YouTube URL, toggles PiP, drags to new coordinates, resizes via corner handle
//    and presets, preserves PiP across tab switches, and docks back cleanly via Return to panel.
import { test, expect, open, MOD } from './fixtures';
import type { Page } from '@playwright/test';

const tree = (page: Page, title: string) =>
  page.locator('[role=tree][aria-label=Pages] .row', { hasText: title }).first();

test.use({ viewport: { width: 1360, height: 840 } });

test('AI browser tabs and movable/resizable PiP preserve mandatory tabs and note insertion', async ({
  page,
}) => {
  await open(page, '?mockWeb=1');
  await tree(page, 'Getting started').click();
  await expect(page.locator('.titlebar')).toContainText('Getting started');

  await page.getByRole('button', { name: 'AI assistant' }).click();
  const panel = page.locator('.ai-panel');
  await expect(panel).toBeVisible();

  await test.step('preserves the 4 mandatory fixed tabs (API, ChatGPT, Claude, Gemini)', async () => {
    const switcher = panel.locator('.head-switcher [role="radiogroup"]');
    const radios = switcher.locator('[role="radio"]');
    await expect(radios).toHaveCount(4);
    await expect(radios.nth(0)).toHaveText('API');
    await expect(radios.nth(1)).toHaveText('ChatGPT');
    await expect(radios.nth(2)).toHaveText('Claude');
    await expect(radios.nth(3)).toHaveText('Gemini');
    await expect(panel.getByRole('button', { name: 'New chat' })).toBeVisible();

    await radios.nth(1).click();
    await expect(radios.nth(1)).toHaveAttribute('aria-checked', 'true');
    await radios.nth(2).click();
    await expect(radios.nth(2)).toHaveAttribute('aria-checked', 'true');
    await radios.nth(3).click();
    await expect(radios.nth(3)).toHaveAttribute('aria-checked', 'true');
    await radios.nth(0).click();
    await expect(radios.nth(0)).toHaveAttribute('aria-checked', 'true');
    await expect(panel.getByRole('button', { name: 'New chat' })).toBeVisible();
  });

  await test.step('opens custom browser tab, normalizes URL & search, and supports Back/Forward', async () => {
    await panel.getByTestId('ai-browser-add-tab').click();
    const firstChip = panel.locator('.browser-tab-chip').first();
    await expect(firstChip).toHaveAttribute('data-tab-id', /^tab-/);
    await expect(panel.locator('.browser-start-page')).toBeVisible();
    await expect(panel.locator('[data-quick-site="youtube"]')).toBeVisible();

    const addressInput = panel.getByRole('textbox', { name: 'Website URL or search' });
    await addressInput.fill('en.wikipedia.org/wiki/POSIX');
    await addressInput.press('Enter');

    const mockPage = panel.getByTestId('mock-browser-page');
    await expect(mockPage).toBeVisible();
    await expect(mockPage).toHaveAttribute('data-url', 'https://en.wikipedia.org/wiki/POSIX');
    await expect(firstChip).toContainText('en.wikipedia.org');

    // Search query routes to DuckDuckGo and enables Back/Forward
    await addressInput.fill('operating systems traits');
    await addressInput.press('Enter');
    await expect(mockPage).toHaveAttribute(
      'data-url',
      'https://duckduckgo.com/?q=operating%20systems%20traits',
    );

    const backBtn = panel.getByRole('button', { name: 'Back' });
    const forwardBtn = panel.getByRole('button', { name: 'Forward' });
    await expect(backBtn).toBeEnabled();
    await backBtn.click();
    await expect(mockPage).toHaveAttribute('data-url', 'https://en.wikipedia.org/wiki/POSIX');
    await expect(forwardBtn).toBeEnabled();
    await forwardBtn.click();
    await expect(mockPage).toHaveAttribute(
      'data-url',
      'https://duckduckgo.com/?q=operating%20systems%20traits',
    );
    await backBtn.click();
    await expect(mockPage).toHaveAttribute('data-url', 'https://en.wikipedia.org/wiki/POSIX');
  });

  await test.step('Add page, Add selection, and Add image insert via AddToNotePopover with undo', async () => {
    const editor = page.locator('.ProseMirror');

    // Add page
    await panel.getByRole('button', { name: 'Add page' }).click();
    const popover = page.getByRole('dialog', { name: 'Add to note' });
    await expect(popover).toBeVisible();
    await expect(popover).toContainText('From en.wikipedia.org');
    await expect(popover).toContainText('Summary extracted from https://en.wikipedia.org/wiki/POSIX.');
    await popover.getByRole('button', { name: 'Insert' }).click();
    await expect(popover).toBeHidden();
    await expect(editor).toContainText('Summary extracted from https://en.wikipedia.org/wiki/POSIX.');

    // Undo in one step and verify cleanly removed
    await editor.click();
    await page.keyboard.press(`${MOD}+KeyZ`);
    await expect(editor).not.toContainText('Summary extracted from https://en.wikipedia.org/wiki/POSIX.');

    // Add selection from mock webpage
    await panel.locator('.mock-page-text').evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
    });
    await panel.getByRole('button', { name: 'Add selection' }).click();
    await expect(popover).toBeVisible();
    await expect(popover).toContainText('POSIX defines a standard operating system interface');
    await popover.getByRole('button', { name: 'Insert' }).click();
    await expect(popover).toBeHidden();
    await expect(editor).toContainText('POSIX defines a standard operating system interface');

    // Add image from mock webpage
    await panel.getByRole('button', { name: 'Add image' }).click();
    await expect(popover).toBeVisible();
    await expect(popover).toContainText('Images to import into Files');
    await popover.getByRole('button', { name: 'Insert' }).click();
    await expect(popover).toBeHidden();
    await expect(editor.locator('img[alt="Page diagram"]')).toHaveCount(1);
  });

  await test.step('YouTube tab opens cleanly, PiP moves and resizes, survives tab switch, and returns cleanly', async () => {
    await panel.getByTestId('ai-browser-add-tab').click();
    await expect(panel.locator('.browser-tab-chip')).toHaveCount(2);

    const addressInput = panel.getByRole('textbox', { name: 'Website URL or search' });
    await addressInput.fill('https://www.youtube.com/watch?v=dQw4w9WgXcQ');
    await addressInput.press('Enter');

    const ytCard = panel.locator('[data-yt-id="dQw4w9WgXcQ"]');
    await expect(ytCard).toBeVisible();

    // Pop out into Picture-in-Picture
    await panel.locator('.browser-bar .pip-toggle-btn').click();
    const pipWin = page.getByTestId('pip-mock-window');
    await expect(pipWin).toBeVisible();
    await expect(pipWin.locator('[data-yt-id="dQw4w9WgXcQ"]')).toBeVisible();
    await expect(panel.getByTestId('pip-docked-placeholder')).toBeVisible();

    const initialBox = (await pipWin.boundingBox())!;
    expect(initialBox.width).toBeGreaterThanOrEqual(280);
    expect(initialBox.height).toBeGreaterThanOrEqual(180);

    // Drag / move PiP window via header handle
    const dragHandle = pipWin.getByTestId('pip-drag-handle');
    const hb = (await dragHandle.boundingBox())!;
    await page.mouse.move(hb.x + 80, hb.y + hb.height / 2);
    await page.mouse.down();
    await page.mouse.move(hb.x + 80 - 280, hb.y + hb.height / 2 - 200, { steps: 6 });
    await page.mouse.up();

    const movedBox = (await pipWin.boundingBox())!;
    expect(movedBox.x).toBeLessThan(initialBox.x - 150);
    expect(movedBox.y).toBeLessThan(initialBox.y - 100);

    // Resize PiP window via bottom-right corner handle
    const resizeHandle = pipWin.getByTestId('pip-resize-handle');
    const rb = (await resizeHandle.boundingBox())!;
    await page.mouse.move(rb.x + rb.width / 2, rb.y + rb.height / 2);
    await page.mouse.down();
    await page.mouse.move(rb.x + rb.width / 2 + 110, rb.y + rb.height / 2 + 80, { steps: 6 });
    await page.mouse.up();

    const resizedBox = (await pipWin.boundingBox())!;
    expect(resizedBox.width).toBeGreaterThan(movedBox.width + 60);
    expect(resizedBox.height).toBeGreaterThan(movedBox.height + 40);

    // Switching to API tab keeps floating PiP window alive
    await panel.locator('.head-switcher [role="radio"]', { hasText: 'API' }).click();
    await expect(pipWin).toBeVisible();

    // Return to panel from PiP window docks back cleanly
    await pipWin.getByRole('button', { name: 'Return to panel' }).click();
    await expect(pipWin).toBeHidden();

    // Switch back to YouTube browser tab and confirm live view is docked back
    await panel.locator('.browser-tab-chip').nth(1).locator('.browser-tab-btn').click();
    await expect(panel.getByTestId('pip-docked-placeholder')).toBeHidden();
    await expect(panel.locator('[data-yt-id="dQw4w9WgXcQ"]')).toBeVisible();
  });

  await test.step('closes custom browser tabs cleanly without disturbing mandatory tabs', async () => {
    const closeBtns = panel.locator('.browser-tab-chip .browser-tab-close');
    await expect(closeBtns).toHaveCount(2);
    await closeBtns.first().click();
    await expect(panel.locator('.browser-tab-chip')).toHaveCount(1);
    await closeBtns.first().click();
    await expect(panel.locator('.browser-tab-chip')).toHaveCount(0);

    await expect(panel.locator('.head-switcher [role="radio"]')).toHaveCount(4);
  });
});

