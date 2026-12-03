// A deterministic transport for screenshot comparisons of the unmodified Vue UI.
// This is used only by reference.vite.config.ts, never by the Rust application.
(() => {
  localStorage.setItem('lang', 'cn');
  const configs = new Map();
  const callbacks = new Map();
  let callbackId = 1;
  const uuid = (id) => {
    const compact = id.replaceAll('-', '');
    return Object.fromEntries([1, 2, 3, 4].map((n) => [`part${n}`, parseInt(compact.slice((n - 1) * 8, n * 8), 16)]));
  };
  window.__TAURI_OS_PLUGIN_INTERNALS__ = { type: 'windows', platform: 'windows', family: 'windows', eol: '\r\n', version: '11', arch: 'x86_64' };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
    transformCallback(callback) { const id = callbackId++; callbacks.set(id, callback); return id; },
    unregisterCallback(id) { callbacks.delete(id); },
    convertFileSrc(path) { return path; },
    async invoke(command, args = {}) {
      switch (command) {
        case 'easytier_version': return '2.7.1';
        case 'is_client_running': return true;
        case 'uses_user_tray': return true;
        case 'get_service_status': return 'NotInstalled';
        case 'get_management_status': return { running_instances: [], desired_enabled: [], runtime_state_known: true, last_outcome: {} };
        case 'list_network_instance_ids':
          return { running_inst_ids: [], disabled_inst_ids: [...configs.keys()].map(uuid) };
        case 'save_network_config': configs.set(args.cfg.instance_id, args.cfg); return;
        case 'get_config': return configs.get(args.instanceId);
        case 'get_network_metas':
          return { metas: Object.fromEntries((args.instanceIds || []).map((id) => [id, { inst_id: uuid(id), network_name: configs.get(id)?.network_name || 'easytier', config_permission: 0 }])) };
        case 'load_configs':
          for (const entry of args.configs || []) configs.set(entry.config.instance_id, entry.config);
          return;
        case 'plugin:event|listen': return callbackId++;
        case 'plugin:path|resolve_directory': return 'C:\\Users\\example\\AppData\\Local\\EasyTier';
        case 'plugin:path|join': return (args.paths || []).join('\\');
        default: return null;
      }
    },
  };
})();
