    const pluginAppearance = {
      salary: ['salary', 'linear-gradient(135deg, #10B981, #059669)', 'ai'],
      wallpaper: ['wallpaper', 'linear-gradient(135deg, #0EA5E9, #0284C7)', 'desktop'],
    };
    const pluginDescriptions = {
      salary: '根据薪资和工时计算今日收益，支持隐私模式。',
      wallpaper: '通过独立面板管理和切换桌面壁纸。',
    };
    const installedOrder = ['salary', 'wallpaper'];
    let nativeState = null;
    let marketLoaded = false;
    let marketDiagnostic = '';
    let pendingOperation = '';
    let pendingPlugin = '';
    let awaitingRegistryResult = false;
    let nativeActive = true;
    let syncTimer;

    function sendNative(type, fields = {}) {
      window.ipc?.postMessage(JSON.stringify({ type, ...fields }));
    }

    function requestNative(operation, id = '') {
      if (pendingOperation || nativeState?.busy) return false;
      pendingOperation = operation;
      pendingPlugin = id;
      sendNative('request', { operation, id });
      return true;
    }

    function escapeHtml(value) {
      const entities = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
      return String(value ?? '').replace(/[&<>"']/g, char => entities[char]);
    }

    function getAppearance(plugin) {
      return pluginAppearance[plugin.id] ?? ['ai', '#64748B', plugin.kind === 'data' ? 'info' : 'desktop'];
    }

    function groupsFor(plugin) {
      const groups = (plugin.slots ?? []).filter(slot => slot.template !== "salary").map(slot => ({
        exclusive: 'capsule', queued: 'capsule', grid: 'grid', preemptive: 'notify',
      })[slot.mode]).filter(Boolean);
      if (plugin.kind === 'sidecar' || plugin.kind === 'window') groups.push('sidecar');
      return [...new Set(groups)];
    }

    function versionLabel(version) {
      return version?.startsWith('v') ? version : version ? 'v' + version : '';
    }

    function receiveNative(next) {
      const previous = nativeState;
      const finished = !next.busy && previous?.requestRevision !== next.requestRevision;
      const operation = pendingOperation;
      const pickedRegistry = !!previous && next.registry !== previous.registry;
      if (pickedRegistry && next.busy) awaitingRegistryResult = true;
      const registryCheckDone = finished && (operation === 'store_list' || awaitingRegistryResult);
      nativeState = next;
      if (registryCheckDone) {
        marketLoaded = true;
        awaitingRegistryResult = false;
      }
      if (finished) {
        pendingOperation = '';
        pendingPlugin = '';
      }
      if (state.darkMode !== next.dark) {
        state.darkMode = next.dark;
        updateThemeUI();
      }
      if (next.status && next.status !== previous?.status) showToast(next.status);
      if (next.feature !== previous?.feature) {
        document.getElementById('extensionCenter').toggleAttribute('data-builtin', !!next.feature);
        document.getElementById('configDrawer').classList.remove('open');
        document.getElementById('configSaveBar').classList.add('hidden');
        state.activeConfigId = null;
        closeModal();
      }
      const listsChanged = !previous
        || JSON.stringify([next.installed, next.market]) !== JSON.stringify([previous.installed, previous.market]);
      if (listsChanged || next.busy !== previous?.busy || next.storeDiagnostic !== previous?.storeDiagnostic) {
        marketDiagnostic = next.storeDiagnostic;
        state.offlineMode = !!marketDiagnostic && !next.market.length;
        const market = new Map(next.market.map(plugin => [plugin.id, plugin]));
        const cardOrder = id => installedOrder.includes(id) ? installedOrder.indexOf(id) : installedOrder.length;
        state.installedPlugins = [...next.installed]
          .sort((a, b) => cardOrder(a.id) - cardOrder(b.id))
          .map(plugin => {
          const [iconKey, iconBg] = getAppearance(plugin);
          const remote = market.get(plugin.id);
          const groups = groupsFor(plugin);
          const health = { running: 'running', starting: 'reloading', retrying: 'reloading', failed: 'crashed' }[plugin.state] ?? 'stopped';
          return {
            id: plugin.id, name: escapeHtml(plugin.name),
            description: escapeHtml(remote?.description || pluginDescriptions[plugin.id] || plugin.detail),
            version: escapeHtml(versionLabel(plugin.version)), form: groups.includes('sidecar') ? 'sidecar' : 'island',
            latestVersion: remote?.updatable && remote.version !== plugin.version ? escapeHtml(versionLabel(remote.version)) : null,
            iconKey, iconBg, enabled: health === 'running' || health === 'reloading',
            health, healthMsg: escapeHtml(plugin.diagnostic || plugin.detail), dev: plugin.dev,
          };
        });
        const byId = new Map(next.installed.map(plugin => [plugin.id, plugin]));
        state.marketplacePlugins = next.market.map(plugin => {
          const [iconKey, iconBg, category] = getAppearance(plugin);
          const installed = byId.get(plugin.id);
          const updatable = plugin.updatable && installed && installed.version !== plugin.version;
          return {
            id: plugin.id, name: escapeHtml(plugin.name), description: escapeHtml(plugin.description || plugin.detail),
            version: escapeHtml(versionLabel(plugin.version)), category, iconKey, iconBg,
            form: plugin.kind === 'sidecar' || plugin.kind === 'window' ? 'sidecar' : 'island',
            compat: '', updatable,
            installState: pendingOperation === 'store_install' && pendingPlugin === plugin.id
              ? 'installing' : installed && !updatable ? 'installed' : 'idle',
          };
        });
        if (listsChanged) {
          renderInstalled();
          positionSlider();
        }
        renderMarketplace();
      }
      if (registryCheckDone && !next.storeDiagnostic && next.market.length) {
        const updatableCount = state.installedPlugins.filter(p => p.latestVersion).length;
        showToast(
          updatableCount > 0
            ? `已检测到 ${next.market.length} 个插件（${updatableCount} 个可更新）`
            : `已检测到 ${next.market.length} 个插件，当前均为最新版本`,
          'success'
        );
      }
      if (next.feature && next.selected !== next.feature) {
        document.getElementById('configDrawer').classList.add('open');
        if (next.featureError !== previous?.featureError || next.feature !== previous?.feature || state.activeConfigId) {
          const content = document.getElementById('configContent');
          const message = document.createElement('p');
          message.setAttribute('role', 'status');
          message.textContent = next.featureError || '正在读取设置…';
          content.replaceChildren(message);
          if (next.featureError) {
            const retry = document.createElement('button');
            retry.textContent = '重试';
            retry.className = 'config-tool';
            retry.onclick = () => requestNative('read', next.feature);
            content.appendChild(retry);
          }
        }
        state.activeConfigId = null;
        return;
      }
      if (next.selected && next.selected !== state.activeConfigId) {
        state.activeConfigId = next.selected;
        document.getElementById('configBreadcrumbName').textContent = next.selectedTitle;
        document.getElementById('configDrawer').classList.add('open');
        document.getElementById('configContent').scrollTop = 0;
        if (!next.feature) document.getElementById('closeConfigBtn').focus();
        renderNativeFields(next);
      } else if (!next.selected && state.activeConfigId) {
        state.activeConfigId = null;
        document.getElementById('configDrawer').classList.remove('open');
        document.getElementById('configSaveBar').classList.add('hidden');
      }
      const saved = (operation === 'save' || operation === 'reset_settings') && next.status.startsWith('已保存');
      if (next.selected && finished && (operation === 'discard' || saved)) {
        renderNativeFields(next);
        document.getElementById('configSaveBar').classList.add('hidden');
        if (saved) {
          const syncIndicator = document.getElementById('syncStatusPill');
          clearTimeout(syncTimer);
          syncIndicator.classList.remove('opacity-0');
          syncTimer = setTimeout(() => syncIndicator.classList.add('opacity-0'), 2400);
        }
      }
      const workHours = document.getElementById('salaryWorkHours');
      const workHoursField = next.fields.find(field => field.kind === 8);
      if (workHours && workHoursField && workHours.value !== workHoursField.value) {
        workHours.value = workHoursField.value;
      }
      document.querySelectorAll('#configContent input, #configContent select, #configContent textarea, #configContent button, #saveTextChangesBtn')
        .forEach(input => { input.disabled = next.busy; });
    }
    window.receiveNative = receiveNative;
    window.setNativeActive = active => { nativeActive = active; };

    setInterval(() => {
      if (nativeActive && !nativeState?.feature && state.activeTab !== 'marketplace' && !state.activeConfigId) requestNative('list');
    }, 3000);

    function renderNativeFields(snapshot) {
      const content = document.getElementById('configContent');
      content.replaceChildren();
      const plugin = state.installedPlugins.find(item => item.id === snapshot.selected);
      const [icon, iconBackground] = getAppearance({ id: snapshot.selected });
      const version = plugin?.version
        ? '<span class="text-[11.5px] font-semibold px-2 py-0.5 rounded-md" style="background:var(--surface-muted);color:var(--text-secondary)">' + plugin.version + '</span>'
        : '';
      const meta = document.createElement('div');
      meta.className = 'ext-card';
      meta.innerHTML = '<div class="flex flex-wrap items-start justify-between gap-4">' +
        '<div class="flex items-start gap-3.5 min-w-0 flex-1"><div class="w-12 h-12 rounded-2xl flex items-center justify-center text-white shrink-0 shadow-md" style="background:' +
        iconBackground + '">' + (ICONS[icon] || ICONS.ai) + '</div>' +
        '<div class="min-w-0"><div class="flex items-center gap-2 flex-wrap"><h2 class="text-[16px] font-bold">' +
        escapeHtml(snapshot.selectedTitle) + '</h2>' + version + '</div><p class="text-[12.5px] mt-1" style="color:var(--text-secondary)">' +
        (plugin?.description ?? escapeHtml(pluginDescriptions[snapshot.selected])) + '</p></div></div><div class="flex items-center gap-2 shrink-0">' +
        '<button class="config-tool" id="cfgRestartBtn">重启进程</button>' +
        '<button class="config-tool" id="cfgSchemaBtn">查看 Manifest Schema</button>' +
        '<button class="config-tool text-rose-500" id="cfgResetBtn">恢复默认</button></div></div>' +
        '<pre id="manifestJsonBox" class="hidden mt-4 text-[11.5px] font-mono p-3.5 rounded-xl overflow-x-auto custom-scroll" style="background:#0F172A;color:#E2E8F0;max-height:200px"></pre>';
      content.appendChild(meta);
      const schema = document.getElementById('manifestJsonBox');
      schema.textContent = JSON.stringify(snapshot.schema ?? [], null, 2);
      document.getElementById('cfgRestartBtn').onclick = () => restartPlugin(snapshot.selected);
      document.getElementById('cfgSchemaBtn').onclick = () => schema.classList.toggle('hidden');
      document.getElementById('cfgResetBtn').onclick = () => {
        openModal('<h3 class="text-[14px] font-bold">恢复插件默认设置？</h3>' +
          '<p class="mt-3 text-[13px]">当前配置将被替换。</p>' +
          '<div class="mt-5 flex justify-end gap-2"><button id="cancelReset" class="px-3 py-2">取消</button>' +
          '<button id="confirmReset" class="rounded-xl bg-rose-500 px-3 py-2 text-white">恢复默认</button></div>');
        document.getElementById('cancelReset').onclick = closeModal;
        document.getElementById('confirmReset').onclick = () => {
          if (requestNative('reset_settings', snapshot.selected)) closeModal();
        };
      };
      const panel = document.createElement('div');
      panel.className = 'ext-card native-form';
      content.appendChild(panel);
      if (!snapshot.fields.length) panel.textContent = '此插件未声明设置项。';
      for (const field of snapshot.fields) {
        const label = document.createElement('label');
        label.className = 'native-field config-row';
        const heading = document.createElement('span');
        heading.className = 'config-label';
        heading.textContent = field.label;
        label.appendChild(heading);
        const control = document.createElement('div');
        control.className = 'config-control';
        label.appendChild(control);
        if (field.kind === 8) {
          const output = document.createElement('output');
          output.id = 'salaryWorkHours';
          output.className = 'salary-work-hours';
          output.value = field.value;
          control.appendChild(output);
          panel.appendChild(label);
          continue;
        }
        if (field.kind === 0) {
          const toggle = document.createElement('button');
          toggle.type = 'button';
          toggle.className = 'jelly-toggle';
          toggle.setAttribute('role', 'switch');
          toggle.setAttribute('aria-label', field.label);
          toggle.innerHTML = '<span class="jelly-toggle-thumb"></span>';
          const setChecked = checked => {
            toggle.classList.toggle('on', checked);
            toggle.setAttribute('aria-checked', String(checked));
          };
          setChecked(field.value === 'true');
          toggle.onclick = () => {
            const checked = !toggle.classList.contains('on');
            setChecked(checked);
            sendNative('edit', { key: field.key, value: String(checked) });
            document.getElementById('configSaveBar').classList.remove('hidden');
          };
          control.appendChild(toggle);
          panel.appendChild(label);
          continue;
        }
        const input = document.createElement(field.kind === 1 ? 'select' : field.kind === 5 ? 'textarea' : 'input');
        if (field.kind === 1) {
          for (const option of field.options) input.add(new Option(option, option));
          input.value = field.value;
        } else if (field.kind === 6) {
          input.type = 'range';
          input.min = '0';
          input.max = field.slideMax;
          input.step = '1';
          input.value = field.slideIndex;
          const output = document.createElement('output');
          output.className = 'config-range-value';
          const update = () => { output.value = String(Number((field.slideMin + field.slideStep * Number(input.value)).toFixed(6))); };
          update();
          input.addEventListener('input', update);
          control.appendChild(output);
        } else {
          if (field.kind === 4) input.type = 'password';
          if (field.kind === 3) input.inputMode = 'decimal';
          if (field.kind === 7) {
            input.type = 'time';
            input.required = true;
            input.setAttribute('aria-label', field.label);
          }
          input.value = field.value;
        }
        input.addEventListener('input', () => {
          if (field.kind === 6) sendNative('slide', { key: field.key, position: Number(input.value) });
          else sendNative('edit', { key: field.key, value: input.value });
          document.getElementById('configSaveBar').classList.remove('hidden');
        });
        control.prepend(input);
        if (field.kind === 4) {
          const reveal = document.createElement('button');
          reveal.type = 'button';
          reveal.className = 'config-tool';
          reveal.textContent = '显示';
          reveal.onclick = () => {
            const masked = input.type === 'password';
            input.type = masked ? 'text' : 'password';
            reveal.textContent = masked ? '隐藏' : '显示';
          };
          control.appendChild(reveal);
        }
        panel.appendChild(label);
      }
    }

    function openConfigDrawer(id) { requestNative('read', id); }
    function closeConfigDrawer() {
      if (state.activeConfigId) requestNative('close', state.activeConfigId);
    }
    function restartPlugin(id) { requestNative('reload', id); }
    function togglePlugin(id) {
      const plugin = state.installedPlugins.find(item => item.id === id);
      if (plugin) requestNative(plugin.enabled ? 'stop' : 'reload', id);
    }
    function runInPlaceUpdate(id) { startMarketInstall(id); }
    function startMarketInstall(id) {
      if (requestNative('store_install', id)) {
        const plugin = state.marketplacePlugins.find(item => item.id === id);
        if (plugin) plugin.installState = 'installing';
        renderMarketplace();
      }
    }
    function openLogsModal(id) {
      const plugin = state.installedPlugins.find(item => item.id === id);
      if (!plugin) return;
      openModal('<header class="flex items-center justify-between gap-3">' +
        '<h3 class="text-[14px] font-semibold">插件进程状态</h3>' +
        '<button id="closeProcessStatus" class="px-3 py-2">关闭</button></header>' +
        '<p class="mt-3 text-[13px]">' + plugin.healthMsg + '</p>', true);
      document.getElementById('closeProcessStatus').onclick = closeModal;
    }
    function openUninstallModal(id) {
      const plugin = state.installedPlugins.find(item => item.id === id);
      if (!plugin || plugin.dev) return;
      openModal('<h3 class="text-[14px] font-bold">卸载 ' + plugin.name + '？</h3>' +
        '<p class="mt-3 text-[13px]">插件及该安装的配置将被删除。</p>' +
        '<div class="mt-5 flex justify-end gap-2"><button id="cancelUninstall" class="px-3 py-2">取消</button>' +
        '<button id="confirmUninstall" class="rounded-xl bg-rose-500 px-3 py-2 text-white">确认卸载</button></div>');
      document.getElementById('cancelUninstall').onclick = closeModal;
      document.getElementById('confirmUninstall').onclick = () => {
        if (requestNative('store_uninstall', id)) closeModal();
      };
    }

    document.getElementById('closeConfigBtn').onclick = closeConfigDrawer;
    document.getElementById('configScrim').onclick = closeConfigDrawer;
    document.addEventListener('keydown', event => {
      if (event.key !== 'Escape') return;
      if (!document.getElementById('modalBackdrop').classList.contains('hidden')) {
        closeModal();
      } else if (state.activeConfigId && !nativeState?.feature) {
        closeConfigDrawer();
      } else {
        return;
      }
      event.preventDefault();
    });
    document.getElementById('discardTextChangesBtn').onclick = () => requestNative('discard', state.activeConfigId);
    document.getElementById('saveTextChangesBtn').onclick = () => {
      for (const input of document.querySelectorAll('#configContent input[type="time"]')) {
        if (!input.reportValidity()) return;
      }
      requestNative('save', state.activeConfigId);
    };
    document.getElementById('checkUpdatesBtn').onclick = () => requestNative('store_list');
    document.getElementById('retryNetworkBtn').onclick = () => requestNative('store_list');
    function openLocalDirModal() {
      openModal('<h3 class="text-[14px] font-bold">本地目录 / 索引源检测插件版本</h3>' +
        '<p class="mt-2 text-[12px]" style="color:var(--text-secondary)">输入包含 .zip 插件包、registry.json 或插件子目录（manifest.json）的本地路径，或填写远程索引地址。</p>' +
        '<div class="mt-3 flex items-center gap-2">' +
        '<input id="registryInput" class="flex-1 min-w-0 rounded-xl px-3 py-2 text-[12.5px]" style="background:var(--surface-muted);color:var(--text-primary);border:1px solid var(--border-subtle)" placeholder="输入本地目录路径或索引地址，留空使用默认源">' +
        '<button id="pickLocalDir" type="button" class="config-tool shrink-0">选择目录…</button></div>' +
        '<div class="mt-4 flex justify-end gap-2">' +
        '<button id="cancelRegistry" type="button" class="px-3 py-2 text-[12.5px]">取消</button>' +
        '<button id="applyRegistry" type="button" class="rounded-xl bg-blue-600 px-3.5 py-2 text-[12.5px] font-semibold text-white">检测版本</button></div>');
      const input = document.getElementById('registryInput');
      input.value = nativeState?.registry ?? '';
      input.focus();
      input.select();
      const apply = () => {
        sendNative('registry', { url: input.value });
        closeModal();
        marketLoaded = true;
        switchTab('marketplace');
        requestNative('store_list');
      };
      document.getElementById('cancelRegistry').onclick = closeModal;
      document.getElementById('applyRegistry').onclick = apply;
      document.getElementById('pickLocalDir').onclick = () => {
        closeModal();
        marketLoaded = true;
        switchTab('marketplace');
        sendNative('pick_directory');
      };
      input.addEventListener('keydown', event => {
        if (event.key === 'Enter') {
          event.preventDefault();
          apply();
        }
      });
    }
    document.querySelectorAll('#topMoreMenu [data-action]').forEach(button => {
      button.onclick = () => {
        if (button.dataset.action === 'local-zip') sendNative('local_install');
        if (button.dataset.action === 'local-dir-check') openLocalDirModal();
        if (button.dataset.action === 'hot-reload') requestNative('scan');
        if (button.dataset.action === 'open-dir') sendNative('open_directory');
        if (button.dataset.action === 'toggle-offline') openLocalDirModal();
      };
    });
