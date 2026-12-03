const { chromium } = require('../tools/visual-test/node_modules/playwright');
const fs = require('node:fs');
const path = require('node:path');

let browser;
(async () => {
  const output = path.resolve(__dirname, '../artifacts');
  fs.mkdirSync(output, { recursive: true });
  browser = await chromium.launch({
    headless: true, executablePath: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  });
  const context = await browser.newContext({ viewport: { width: 800, height: 600 }, locale: 'zh-CN', colorScheme: 'light' });
  const page = await context.newPage();
  page.on('pageerror', error => console.log('PAGE ERROR:', error.message));
  await page.goto('http://127.0.0.1:1420', { waitUntil: 'domcontentloaded', timeout: 90000 });
  await page.getByText('未选择网络', { exact: true }).waitFor({ timeout: 60000 });
  await page.screenshot({ path: path.join(output, 'reference-empty.png') });
  await page.getByRole('button', { name: '创建新网络', exact: true }).click();
  await page.getByText('基础设置', { exact: true }).waitFor();
  await page.screenshot({ path: path.join(output, 'reference-config.png') });
  console.log(await page.locator('body').innerText());
  await page.getByText('高级设置', { exact: true }).click();
  await page.screenshot({ path: path.join(output, 'reference-advanced.png') });
  console.log('Saved original Vue UI screenshots to', output);
})().catch(error => { console.error(error); process.exitCode = 1; })
  .finally(async () => { await browser?.close(); });
