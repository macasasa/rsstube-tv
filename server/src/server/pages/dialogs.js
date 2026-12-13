// Menus, questions and short notes. Each is a <dialog>: the browser keeps the focus
// inside it, Escape closes it, and the page behind can't be clicked by mistake.

import { h, t, icon, folderIcon, folderIcons, folderIconLabel } from './base.js';

// Shows `content` in a dialog; resolves with what `close(value)` was given, or
// null when it was dismissed (Escape, a click outside).
export function modal(className, build) {
  return new Promise((resolve) => {
    const dialog = h('dialog.' + className);
    let result = null;
    const close = (value) => { result = value; dialog.close(); };
    dialog.addEventListener('close', () => { dialog.remove(); resolve(result); });
    // A click on the dark backdrop is the dialog itself, not its content.
    dialog.addEventListener('click', (event) => { if (event.target === dialog) close(null); });
    // append would write a null out as the word "null".
    dialog.append(...[build(close)].flat().filter(Boolean));
    document.body.appendChild(dialog);
    dialog.showModal();
  });
}

// A list of choices, beside the button that opened it when there is room.
// items: [{label, value, icon, danger, checked, detail} | {heading} | null]
export function menu({ title = null, message = null, items, anchor = null }) {
  return modal('menu', (close) => {
    const list = h('div.menu-items');
    if (title) list.appendChild(h('div.menu-title', h('span.menu-title-text', title), message ? h('small', message) : null));
    for (const item of items.filter(Boolean)) {
      if (item.heading) { list.appendChild(h('div.menu-heading', item.heading)); continue; }
      list.appendChild(h('button.menu-item' + (item.danger ? '.danger' : ''), { type: 'button', onclick: () => close(item.value) },
        item.leading || (item.icon ? icon(item.icon) : h('span.icon')), h('span.menu-label', item.label, item.detail ? h('small', item.detail) : null),
        item.checked ? icon('check') : null));
    }
    if (anchor) {
      // Placed once the menu has a size: below the button, or above it near the bottom.
      requestAnimationFrame(() => {
        const dialog = list.parentElement;
        const at = anchor.getBoundingClientRect();
        const size = dialog.getBoundingClientRect();
        if (window.innerWidth < 640) return; // a phone: a sheet at the bottom
        dialog.classList.add('anchored');
        const left = Math.min(Math.max(8, at.right - size.width), window.innerWidth - size.width - 8);
        const below = at.bottom + 6;
        const top = below + size.height > window.innerHeight - 8 ? Math.max(8, at.top - size.height - 6) : below;
        dialog.style.left = `${left}px`;
        dialog.style.top = `${top}px`;
      });
    }
    return list;
  });
}

export function confirm({ title, message = null, ok = t('OK'), danger = false }) {
  return modal('ask', (close) => [
    h('h2', title), message ? h('p', message) : null,
    h('div.buttons.end', h('button', { type: 'button', onclick: () => close(false) }, t('Cancel')),
      h('button.' + (danger ? 'danger-fill' : 'primary'), { type: 'button', autofocus: true, onclick: () => close(true) }, ok))
  ]).then((answer) => answer === true);
}

// A note with one button.
export function alert(title, message = null) {
  return modal('ask', (close) => [
    h('h2', title), message ? h('p', message) : null,
    h('div.buttons.end', h('button.primary', { type: 'button', autofocus: true, onclick: () => close(true) }, t('OK')))
  ]);
}

// One line of text. `check(value)` may answer a problem to show (and keep the
// question open), or null when the value was taken.
export function prompt({ title, message = null, value = '', placeholder = '', ok = t('OK'), cancel = t('Cancel'), type = 'text', inputmode = null, check = null, extra = null }) {
  return modal('ask', (close) => {
    const input = h('input', { type, value, placeholder, autocomplete: 'off', spellcheck: false, autocapitalize: 'off', inputmode });
    const problem = h('p.message.bad');
    const submit = h('button.primary', { type: 'submit' }, ok);
    const form = h('form', { async onsubmit(event) {
      event.preventDefault();
      if (!check) { close(input.value); return; }
      submit.disabled = true;
      const said = await check(input.value);
      submit.disabled = false;
      if (said) { problem.textContent = said; input.select(); return; }
      close(input.value);
    } }, h('h2', title), message ? h('p', message) : null, input, problem,
    h('div.buttons.end',
      extra ? h('button.quiet', { type: 'button', onclick: () => close({ extra: extra.value }) }, extra.label) : null,
      cancel ? h('button', { type: 'button', onclick: () => close(null) }, cancel) : null, submit));
    requestAnimationFrame(() => { input.focus(); input.select(); });
    return form;
  });
}

// A folder's name and its icon, on one screen: New Folder and Edit Folder. Resolves
// with {name, icon} or null. `icon` is the icon's saved name, "folder" for the plain
// one. `check({name, icon})` does the saving and returns what went wrong, or nothing.
export function editFolder({ title, message = null, name = '', icon: current = 'folder', ok = t('Save'), check = null }) {
  return modal('ask.folder-edit', (close) => {
    let chosen = folderIcons().some((group) => group.icons.some((item) => item.name === current)) ? current : 'folder';
    const input = h('input', { type: 'text', value: name, placeholder: t('Name'), autocomplete: 'off', spellcheck: false, autocapitalize: 'off', 'aria-label': t('Name') });
    const problem = h('p.message.bad');
    const submit = h('button.primary', { type: 'submit' }, ok);
    const choices = [];
    const choose = (picked) => { chosen = picked; for (const choice of choices) choice.setAttribute('aria-checked', String(choice.dataset.name === chosen)); };
    const groups = folderIcons().map((group) => h('div.icon-group', h('h3', t(group.title)), h('div.icon-grid', group.icons.map((item) => {
      const choice = h('button.icon-choice', { type: 'button', role: 'radio', title: folderIconLabel(item.name), 'aria-label': folderIconLabel(item.name), dataset: { name: item.name },
        onclick: () => choose(item.name) }, folderIcon(item.name));
      choices.push(choice);
      return choice;
    }))));
    choose(chosen);
    const form = h('form', { async onsubmit(event) {
      event.preventDefault();
      if (!input.value.trim()) { problem.textContent = t('Type a name.'); input.focus(); return; }
      submit.disabled = true;
      const said = check ? await check({ name: input.value.trim(), icon: chosen }) : null;
      submit.disabled = false;
      if (said) { problem.textContent = said; input.select(); return; }
      close({ name: input.value.trim(), icon: chosen });
    } }, h('h2', title), message ? h('p', message) : null, input, problem,
    h('div.icon-groups', { role: 'radiogroup', 'aria-label': t('Icon') }, groups),
    h('div.buttons.end', h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), submit));
    requestAnimationFrame(() => { input.focus(); input.select(); });
    return form;
  });
}

// A note at the bottom of the window that goes by itself.
export function toast(text) {
  const note = h('div.toast', { role: 'status' }, text);
  document.body.appendChild(note);
  requestAnimationFrame(() => note.classList.add('shown'));
  setTimeout(() => { note.classList.remove('shown'); setTimeout(() => note.remove(), 400); }, 3200);
}

// Puts a link on the clipboard. The browser allows that only on a secure page
// (https, or this computer's own address); anywhere else the link is shown,
// selected, to be copied by hand.
export async function copyText(text, { title = t('Copy Link'), done = t('Link copied.') } = {}) {
  try {
    await navigator.clipboard.writeText(text);
    toast(done);
  } catch {
    await prompt({ title, message: t('Copy it from here.'), value: text, ok: t('Done'), cancel: null });
  }
}
