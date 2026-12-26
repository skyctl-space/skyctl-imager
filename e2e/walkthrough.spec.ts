import { test, expect, Page } from '@playwright/test';

// One session on the simulated box, in order: the server keeps its state between steps.
// SHOTS=1 saves a screenshot of every screen into test-results/shots/ to compare with docs/mockups.
const shots = !!process.env.SHOTS;
async function shot(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `test-results/shots/${name}.png` });
}
const screen = (page: Page) => page.locator('main').getAttribute('data-screen');
async function onScreen(page: Page, name: string, timeout = 60_000) {
  await expect(page.locator(`main[data-screen="${name}"]`)).toBeVisible({ timeout });
}

// Brings the server to the action screen with a checked backup, through the API.
async function backedUp(page: Page) {
  const act = (a: object) => page.request.post('/api/act', { data: a });
  const view = async () => (await page.request.get('/api/view')).json();
  await act({ type: 'sim', op: 'auto_on' });
  await act({ type: 'to_start' });
  let v = await view();
  if (v.screen === 'choose_box') {
    await act({ type: 'choose_box', id: 'asiair-plus-rk3568' });
    await act({ type: 'next' });
    v = await view();
  }
  if (!v.has_checked_backup) {
    await act({ type: 'choose_action', action: 'backup' });
    await act({ type: 'next' });
    await expect.poll(async () => (await view()).seen, { timeout: 15_000 }).toBe('loader');
    await act({ type: 'start_backup' });
    await expect.poll(async () => (await view()).screen, { timeout: 60_000 }).toBe('backup_done');
    await act({ type: 'to_start' });
  }
}

test('back up, install SkyCtl, restore, on the simulated box', async ({ page }) => {
  const errors: string[] = [];
  // A 409 is the server refusing an act on purpose (the short password below).
  page.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('409')) errors.push(m.text()); });
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto('/');

  // i01: one supported box, the others dashed with their reason.
  await onScreen(page, 'choose_box');
  await expect(page.getByTestId('box-asiair-plus-cm4')).toHaveAttribute('aria-disabled', 'true');
  await expect(page.getByTestId('box-asiair-plus-rk3568')).toHaveAttribute('aria-pressed', 'true');
  await shot(page, 'i01-choose-box');
  await page.getByTestId('box-asiair-plus-rk3568').click();
  await page.getByTestId('next').click();

  // i02a: only Back up opens on a first visit.
  await onScreen(page, 'choose_action');
  await expect(page.getByTestId('action-install')).toHaveAttribute('aria-disabled', 'true');
  await expect(page.getByTestId('action-restore')).toHaveAttribute('aria-disabled', 'true');
  await shot(page, 'i02a-choose-action');
  await page.getByTestId('action-backup').click();
  await page.getByTestId('next').click();

  // Back up over download mode: the simulated person plugs the box in by themselves.
  await onScreen(page, 'backup_connect');
  await shot(page, 'b01-backup-connect');
  await expect(page.getByTestId('start-backup')).toBeEnabled({ timeout: 10_000 });
  await page.getByTestId('start-backup').click();
  await onScreen(page, 'backup_copy');
  await expect(page.getByTestId('parts')).toContainText('System');
  await shot(page, 'i04b-copying');
  await onScreen(page, 'backup_done');
  await expect(page.getByTestId('parts')).not.toContainText('Copying');
  await shot(page, 'i04c-backup-done');
  await page.getByTestId('install-next').click();

  // i05: SkyCtl preselected.
  await onScreen(page, 'choose_system');
  await expect(page.locator('aside')).toContainText('SkyCtl 1.0 (on Base 2027.01)');
  await shot(page, 'i05a-choose-system');
  await page.getByTestId('next').click();

  // i06: the reset button test. The simulated box is still in download mode from the
  // backup, so the app sees it at once and asks to leave download mode.
  await onScreen(page, 'reset_leave');
  await shot(page, 'i06b-reset-leave');
  await expect(page.getByTestId('next')).toBeEnabled({ timeout: 15_000 });
  await page.getByTestId('next').click();

  // i07a: settings; a short password is refused with the reason under the field.
  await onScreen(page, 'settings');
  await page.locator('#f-wifi_password').fill('short');
  await page.locator('#f-country').selectOption('UY');
  await page.getByTestId('next').click();
  await expect(page.getByRole('alert').first()).toContainText('8 to 63');
  await page.locator('#f-wifi_password').fill('a-long-password');
  await shot(page, 'i07a-settings');
  await page.getByTestId('next').click();

  // i07d then i07c: greyed until the tick.
  await onScreen(page, 'erase');
  await expect(page.getByTestId('erase-install')).toBeDisabled();
  await shot(page, 'i07d-erase-unticked');
  await page.getByText('I have copied the pictures').click();
  await expect(page.getByTestId('erase-install')).toBeEnabled();
  await shot(page, 'i07c-erase-ticked');
  await page.getByTestId('erase-install').click();

  // Download mode again, then writing, first start, done.
  await onScreen(page, 'writing', 15_000);
  await expect(page.getByTestId('parts')).toContainText('Kernel', { timeout: 30_000 });
  await shot(page, 'i08a-writing');
  await onScreen(page, 'first_start');
  await shot(page, 'first-start');
  await onScreen(page, 'done');
  await expect(page.getByTestId('checks')).not.toContainText('Waiting');
  await shot(page, 'i08b-done');

  // Restore.
  await page.request.post('/api/act', { data: { type: 'to_start' } });
  await page.reload();
  await onScreen(page, 'choose_action');
  await shot(page, 'i02b-choose-action-backed-up');
  // Leave download mode first, so the restore waits for the box like a person would see it.
  await page.getByTestId('sim-unplug').click();
  await page.getByTestId('action-restore').click();
  await page.getByTestId('next').click();
  await onScreen(page, 'restore_confirm');
  await expect(page.getByTestId('erase-restore')).toBeDisabled();
  await page.getByText('I have copied what I want').click();
  await shot(page, 'restore-confirm');
  await page.getByTestId('erase-restore').click();
  await onScreen(page, 'restore_connect');
  await shot(page, 'restore-connect');
  await onScreen(page, 'restore_done');
  await shot(page, 'restore-done');

  expect(errors).toEqual([]);
});

test('a cable pulled while writing, then write again; Maskrom stops', async ({ page }) => {
  await backedUp(page);
  await page.goto('/');
  await onScreen(page, 'choose_action');
  await page.getByTestId('sim-auto_off').click();
  await page.getByTestId('sim-unplug').click();
  await page.getByTestId('action-install').click();
  await page.getByTestId('next').click();
  await page.getByTestId('next').click();
  await onScreen(page, 'reset_enter');
  await shot(page, 'i06a-reset-enter');
  await page.getByTestId('sim-plug_loader').click();
  await onScreen(page, 'reset_leave');
  await page.getByTestId('sim-auto_on').click();
  await expect(page.getByTestId('next')).toBeEnabled({ timeout: 15_000 });
  await page.getByTestId('next').click();
  await onScreen(page, 'settings');
  await page.locator('#f-wifi_password').fill('a-long-password');
  await page.locator('#f-country').selectOption('UY');
  await page.getByTestId('next').click();
  await page.getByText('I have copied the pictures').click();
  await page.getByTestId('sim-fail_write').click();
  await page.getByTestId('erase-install').click();
  await onScreen(page, 'write_failed');
  await expect(page.locator('h1')).toContainText('Writing stopped at');
  await expect(page.locator('main')).toContainText('it is not broken');
  await shot(page, 'i09a-write-failed');
  await expect(page.getByTestId('write-again')).toBeEnabled({ timeout: 15_000 });
  await page.getByTestId('write-again').click();
  await onScreen(page, 'first_start');

  await page.request.post('/api/act', { data: { type: 'to_start' } });
  await page.reload();
  await page.getByTestId('action-backup').click();
  await page.getByTestId('next').click();
  await page.getByTestId('sim-auto_off').click();
  await page.getByTestId('sim-plug_maskrom').click();
  await onScreen(page, 'maskrom');
  await shot(page, 'i09c-maskrom');
});

test('a loader that will not read past 32 MB fails the backup plainly', async ({ page }) => {
  await page.goto('/');
  await page.request.post('/api/act', { data: { type: 'sim', op: 'unplug' } });
  await page.request.post('/api/act', { data: { type: 'sim', op: 'auto_on' } });
  await page.request.post('/api/act', { data: { type: 'to_start' } });
  await page.reload();
  await page.getByTestId('action-backup').click();
  await page.getByTestId('next').click();
  await page.getByTestId('sim-read_limit_on').click();
  await expect(page.getByTestId('start-backup')).toBeEnabled({ timeout: 10_000 });
  await page.getByTestId('start-backup').click();
  await onScreen(page, 'backup_failed');
  await expect(page.locator('h1')).toContainText('would not let its whole system be read');
  await shot(page, 'i09b-backup-refused');
});
