// AI Side Panel end-to-end checks: entry points, drawer geometry, Split View
// coexistence, API streaming chat, Add-to-note preview + single Ctrl+Z undo,
// Web mode switching, themes/palettes, and Settings controls.
import { test, expect, open, MOD } from './fixtures';
import type { Page } from '@playwright/test';

const tree = (page: Page, title: string) =>
  page.locator('[role=tree][aria-label=Pages] .row', { hasText: title }).first();

test.use({ viewport: { width: 1360, height: 840 } });

test('AI side panel: entry points, split view coexistence, API streaming, single-undo insert, and settings', async ({
  page,
}) => {
  await open(page);
  await tree(page, 'Getting started').click();
  await expect(page.locator('.titlebar')).toContainText('Getting started');

  await test.step('closed by default and opens via title bar, shortcut, Ctrl+K, and Ask AI starter', async () => {
    await expect(page.locator('.ai-panel')).toHaveCount(0);

    // 1. Title bar AI button
    await page.getByRole('button', { name: 'AI assistant' }).click();
    await expect(page.locator('.ai-panel')).toHaveCount(1);
    await page.getByRole('button', { name: 'Close AI panel' }).click();
    await expect(page.locator('.ai-panel')).toHaveCount(0);

    // 2. Shortcut Ctrl+Shift+A
    await page.keyboard.press(`${MOD}+Shift+KeyA`);
    await expect(page.locator('.ai-panel')).toHaveCount(1);
    await page.keyboard.press(`${MOD}+Shift+KeyA`);
    await expect(page.locator('.ai-panel')).toHaveCount(0);

    // 3. Ctrl+K command palette
    await page.keyboard.press(`${MOD}+KeyK`);
    await page.keyboard.type('Toggle AI Panel');
    await page.waitForTimeout(150);
    await page.keyboard.press('Enter');
    await expect(page.locator('.ai-panel')).toHaveCount(1);
    await page.keyboard.press(`${MOD}+Shift+KeyA`);
    await expect(page.locator('.ai-panel')).toHaveCount(0);

    // 4. Empty page starter chip "Ask AI"
    await page.keyboard.press(`${MOD}+n`);
    await page.waitForTimeout(300);
    const askAiChip = page.locator('.starters button.starter', { hasText: 'Ask AI' });
    await expect(askAiChip).toHaveCount(1);
    await askAiChip.click();
    await expect(page.locator('.ai-panel')).toHaveCount(1);
  });

  await test.step('resize divider drags smoothly and double-click resets width to 400 px', async () => {
    await page.waitForTimeout(300);
    const sep = page.getByRole('separator', { name: 'Resize AI panel' });
    const box = (await sep.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + 200);
    await page.mouse.down();
    await page.mouse.move(box.x - 100, box.y + 200, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(150);
    const widened = (await page.locator('.ai-panel').boundingBox())!.width;
    expect(widened).toBeGreaterThan(460);

    await sep.dblclick();
    await page.waitForTimeout(150);
    const resetWidth = (await page.locator('.ai-panel').boundingBox())!.width;
    expect(Math.round(resetWidth)).toBe(400);
  });

  await test.step('coexists with Split View and switches to overlay on narrow windows', async () => {
    await page.setViewportSize({ width: 1480, height: 840 });
    await page.waitForTimeout(100);
    await page.keyboard.press(`${MOD}+Shift+Backslash`);
    await page.waitForTimeout(200);
    await page.keyboard.type('Study plan');
    await page.waitForTimeout(150);
    await page.keyboard.press('Enter');
    await expect(page.locator('.side .pane')).toHaveCount(1);
    await expect(page.locator('.ai-panel')).toHaveCount(1);
    await expect(page.locator('.ai-panel.overlay')).toHaveCount(0);

    // Drag Split View divider while AI Panel is open
    const splitSep = page.getByRole('separator', { name: 'Resize split view' });
    const sb = (await splitSep.boundingBox())!;
    await page.mouse.move(sb.x + 1, sb.y + 250);
    await page.mouse.down();
    await page.mouse.move(sb.x - 90, sb.y + 250, { steps: 5 });
    await page.mouse.up();
    await page.waitForTimeout(150);
    await expect(page.locator('.side .pane')).toHaveCount(1);
    await expect(page.locator('.ai-panel')).toHaveCount(1);

    // Close split view
    await page.locator('.side button[aria-label="Close split view"]').click();
    await expect(page.locator('.side .pane')).toHaveCount(0);

    // Narrow viewport switches panel to overlay mode
    await page.setViewportSize({ width: 680, height: 800 });
    await page.waitForTimeout(150);
    await expect(page.locator('.ai-panel.overlay')).toHaveCount(1);

    await page.setViewportSize({ width: 1360, height: 840 });
    await page.waitForTimeout(150);
    await expect(page.locator('.ai-panel.overlay')).toHaveCount(0);
  });

  await test.step('configure API provider in Settings, stream reply, and approve insertion with single Ctrl+Z undo', async () => {
    // Open Settings -> AI via panel button
    await page.getByRole('button', { name: 'AI settings', exact: true }).click();
    const settingsDialog = page.locator('.modal');
    await expect(settingsDialog).toBeVisible();

    // Save OpenAI key (masked last-4 shown), Test connection, select gpt-4o
    const openaiBlock = page.locator('.provider-block', { hasText: 'OpenAI' }).first();
    await openaiBlock.getByPlaceholder('Paste key to save').fill('sk-test-secret-1234');
    await openaiBlock.getByRole('button', { name: 'Save' }).click();
    await expect(openaiBlock).toContainText('••••1234');
    await openaiBlock.getByRole('button', { name: 'Test connection' }).click();
    await expect(openaiBlock).toContainText('Mock connected');

    await page.keyboard.press('Escape');
    await page.waitForTimeout(150);

    // Switch AI model in ChatView ModelBar to OpenAI · gpt-4o
    await page.locator('.model-bar .model-btn').click();
    await page.locator('.picker-pop [id="prov:openai:gpt-4o"]').click();
    await expect(page.locator('.model-bar .model-btn')).toContainText('OpenAI - gpt-4o');

    // Send prompt with Enter
    const composer = page.locator('.composer-input');
    await composer.fill('Explain virtual memory page tables');
    await composer.press('Enter');

    // Wait for streamed assistant reply with KaTeX math, table, code copy, flashcard
    const assistantMsg = page.locator('.msg.assistant').first();
    await expect(assistantMsg.locator('.katex')).not.toHaveCount(0);
    await expect(assistantMsg.locator('table')).toHaveCount(1);
    await expect(assistantMsg.locator('.ai-code-copy')).toHaveCount(1);
    await expect(assistantMsg.locator('.ai-fc-card')).toHaveCount(1);

    // Nothing written to editor yet automatically
    const editor = page.locator('.scroller .ProseMirror');
    await expect(editor).not.toContainText('Study Notes Preview');

    // Click Add to note -> approval dialog opens -> click Insert -> verified in TipTap
    await assistantMsg.getByRole('button', { name: 'Add to note' }).click();
    const insertDlg = page.getByRole('dialog', { name: 'Add to note' });
    await expect(insertDlg).toBeVisible();
    await insertDlg.getByRole('radio', { name: 'End of note' }).click();
    await insertDlg.getByRole('button', { name: 'Insert' }).click();
    await expect(insertDlg).toHaveCount(0);

    // Assistant message marks Added to note and editor now contains math, table, code, flashcard
    await expect(assistantMsg).toContainText('Added to note');
    await expect(editor).toContainText('Study Notes Preview');
    await expect(editor.locator('.math-inline, .math-block')).not.toHaveCount(0);
    await expect(editor.locator('table')).toHaveCount(1);
    await expect(editor.locator('.flashcard')).toHaveCount(1);

    // One single Ctrl+Z undoes the entire AI insertion
    await editor.click();
    await page.keyboard.press(`${MOD}+KeyZ`);
    await page.waitForTimeout(200);
    await expect(editor).not.toContainText('Study Notes Preview');
    await expect(editor.locator('table')).toHaveCount(0);
    await expect(editor.locator('.flashcard')).toHaveCount(0);
  });

  await test.step('Web mode segmented switcher and theme palettes work without errors', async () => {
    await page.locator('.head-switcher').getByRole('radio', { name: 'ChatGPT' }).click();
    await expect(page.locator('.ai-panel')).toContainText('Embedded web providers run only in the desktop app.');

    // Switch back to API and cycle all palettes + light/dark cleanly
    await page.locator('.head-switcher').getByRole('radio', { name: 'API' }).click();
    for (const [theme, palette] of [
      ['light', 'paper'],
      ['dark', 'slate'],
      ['light', 'sage'],
      ['dark', 'rose'],
      ['light', 'dusk'],
      ['dark', 'default'],
    ] as const) {
      await page.evaluate(
        ([tMode, pal]) => {
          document.documentElement.dataset.theme = tMode;
          document.documentElement.dataset.palette = pal;
        },
        [theme, palette],
      );
      await expect(page.locator('.ai-panel')).toBeVisible();
    }
  });

  await test.step('Settings master toggle disables title bar button and chip when turned off', async () => {
    await page.getByRole('button', { name: 'AI settings', exact: true }).click();
    await page.getByRole('switch', { name: 'Enable AI panel' }).click();
    await page.keyboard.press('Escape');
    await expect(page.locator('.ai-panel')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'AI assistant' })).toHaveCount(0);
  });
});

test('AI WebPane loading, failed, 10s blank watchdog states, and Settings web diagnostics', async ({
  page,
  context,
}) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']).catch(() => {});
  await page.clock.install();
  await open(page, '?mockWeb=1');

  await page.evaluate(() => {
    localStorage.setItem(
      'thoughtdesk.devmock.webDiagEvents',
      JSON.stringify([
        {
          id: 1,
          timestampMs: 1700000000000,
          provider: 'claude',
          kind: 'blocked_nav',
          url: 'https://sso.partner-uni.edu/saml/login',
          host: 'sso.partner-uni.edu',
          frameType: 'main',
          userInitiated: false,
          redirect: false,
          detail: 'scripted_top_level_navigation',
        },
      ]),
    );
  });

  await tree(page, 'Getting started').click();
  await page.getByRole('button', { name: 'AI assistant' }).click();
  await page.locator('.head-switcher').getByRole('radio', { name: 'ChatGPT' }).click();

  await test.step('shows Loading spinner then 10-second blank watchdog card', async () => {
    await expect(page.locator('.web-slot')).toContainText('Loading ChatGPT…');
    await page.clock.runFor(10_200);
    await expect(page.locator('.failed-card')).toContainText('ChatGPT is still blank');
    await expect(page.getByRole('button', { name: 'Retry' })).toBeVisible();
    await expect(page.locator('.failed-card').getByRole('button', { name: 'Open in browser' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Show diagnostics' })).toBeVisible();
  });

  await test.step('handles failed state event and jumps from Show diagnostics to Settings', async () => {
    await page.evaluate(() => {
      window.dispatchEvent(
        new CustomEvent('td:mock-web-state', {
          detail: {
            provider: 'chatgpt',
            status: 'failed',
            url: 'https://chatgpt.com/',
            error: 'Mock TLS error',
            recreated: false,
          },
        }),
      );
    });
    await expect(page.locator('.failed-card')).toContainText('Could not load ChatGPT');
    await expect(page.locator('.failed-card')).toContainText('Mock TLS error');

    await page.getByRole('button', { name: 'Show diagnostics' }).click();
    const modal = page.locator('.modal');
    await expect(modal).toBeVisible();
    await expect(modal.locator('#ai-web-diagnostics')).toContainText('sso.partner-uni.edu');
    await expect(modal.locator('#ai-web-diagnostics')).toContainText('scripted_top_level_navigation');
  });

  await test.step('allows blocked host in one click, validates extra domains, copies report, and clears diagnostics', async () => {
    const diag = page.locator('#ai-web-diagnostics');
    await diag.getByRole('button', { name: /Allow this domain/ }).click();
    await expect(diag.getByRole('button', { name: /Allow this domain/ })).toHaveCount(0);

    const extraBox = page.getByRole('textbox', { name: 'Extra allowed domains' });
    await expect(extraBox).toHaveValue('sso.partner-uni.edu');

    // Invalid wildcard rejected cleanly without saving
    await extraBox.fill('sso.partner-uni.edu\n*.bad.example.com');
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.locator('.test-status.err')).toContainText('Invalid domain');

    // Valid multi-line list saves cleanly
    await extraBox.fill('sso.partner-uni.edu\nlogin.campus.edu');
    await page.getByRole('button', { name: 'Apply' }).click();
    await expect(page.locator('.test-status.err')).toHaveCount(0);
    await expect(extraBox).toHaveValue('sso.partner-uni.edu\nlogin.campus.edu');

    // Copy report & Clear
    await diag.getByRole('button', { name: 'Copy report' }).click();
    await diag.getByRole('button', { name: 'Clear' }).click();
    await expect(diag).toContainText('No blocked requests, popups, or load errors logged yet.');
  });
});
