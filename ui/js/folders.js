// A folder's name and its icon, on one screen: New Folder and Edit Folder.

import { h, button, t, padName, folderIcon, folderIcons, folderIconLabel } from './base.js';
import { open } from './dialogs.js';
import { focus } from './nav.js';

// Resolves with {name, icon} or null when backed out of. `icon` is the icon's saved
// name, "folder" for the plain one. `check({name, icon})` does the saving and returns
// what went wrong, in words, or nothing.
export function editFolder({ title, name = '', icon = 'folder', ok = t('Save'), check = null }) {
  return open('prompt.folder-edit', (panel, close) => {
    let chosen = folderIcons().some((group) => group.icons.some((item) => item.name === icon)) ? icon : 'folder';
    const input = h('input', { type: 'text', value: name, placeholder: t('Name'), spellcheck: false, autocomplete: 'off', dataset: { f: '' } });
    const error = h('p.error');
    const said = h('p.icon-name');
    const grid = h('div.icon-grid', { role: 'radiogroup', 'aria-label': t('Icon') });
    const choose = (picked) => {
      chosen = picked;
      for (const choice of grid.children) choice.setAttribute('aria-checked', String(choice.dataset.key === chosen));
      said.textContent = t('Icon: {name}', { name: folderIconLabel(chosen) });
    };
    for (const item of folderIcons().flatMap((group) => group.icons)) {
      grid.appendChild(button('icon-choice', { role: 'radio', dataset: { key: item.name, scroll: 'nearest' }, 'aria-label': folderIconLabel(item.name),
        onclick: () => choose(item.name) }, folderIcon(item.name)));
    }
    choose(chosen);
    let busy = false;
    const send = async () => {
      if (busy) return;
      if (!input.value.trim()) { error.textContent = t('Type a name.'); focus(input); return; }
      busy = true;
      const problem = check ? await check({ name: input.value.trim(), icon: chosen }) : null;
      busy = false;
      if (problem) { error.textContent = problem; focus(input); return; }
      close({ name: input.value.trim(), icon: chosen });
    };
    input.addEventListener('send', send);
    panel.append(h('h2', title), input, error, grid, said,
      h('div.buttons', { dataset: { row: '' } }, button('pill.primary', { onclick: send }, ok), button('pill', { onclick: () => close(null) }, t('Cancel'))),
      h('p.hint', t('With a controller: {steam} + {x} opens the keyboard.', { steam: padName('Steam'), x: padName('X') })));
  }, { initial: (panel) => (name ? panel.querySelector('.icon-choice[aria-checked="true"]') : panel.querySelector('input')) });
}
