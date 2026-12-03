// This config is copied next to the upstream Vite config by reference.ps1.
import original from './vite.config';
import { readFileSync } from 'node:fs';

export default async (environment) => {
  const config = typeof original === 'function' ? await original(environment) : original;
  const mock = readFileSync('../../scripts/reference-mock.js', 'utf8');
  return {
    ...config,
    plugins: [...config.plugins, {
      name: 'reference-transport',
      transformIndexHtml(html) { return html.replace('<head>', `<head><script>${mock}</script>`); },
    }],
  };
};
