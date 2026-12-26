import { defineConfig } from '@playwright/test';
import * as os from 'os';
import * as path from 'path';

// The preview server (crates/imager-preview) on the simulated box, with fresh folders.
const bin = process.env.SKYCTL_IMAGER_PREVIEW || path.join(process.env.CARGO_TARGET_DIR || 'target', 'debug', 'skyctl-imager-preview');
const home = process.env.SKYCTL_IMAGER_E2E_HOME || path.join(os.tmpdir(), 'skyctl-imager-e2e');

export default defineConfig({
  testDir: 'e2e',
  workers: 1,
  timeout: 120_000,
  use: { baseURL: 'http://127.0.0.1:8791', viewport: { width: 1000, height: 680 } },
  projects: [{ name: 'chromium', use: { browserName: 'chromium' } }],
  webServer: {
    command: `rm -rf "${home}" && SKYCTL_IMAGER_HOME="${home}" "${bin}" 8791`,
    url: 'http://127.0.0.1:8791/api/view',
    reuseExistingServer: false,
  },
});
