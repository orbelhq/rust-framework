const METHODS = ['get', 'post', 'put', 'patch', 'delete'];
const nav = document.getElementById('nav');
let spec = null;

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined && text !== null) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function methodTag(method, badge) {
  return el('span', method.toUpperCase(), 'method ' + method + (badge ? ' badge' : ''));
}

/** The schema itself, or the shared one that it names. */
function resolve(schema = {}) {
  return schema.$ref ? spec.components?.schemas?.[schema.$ref.split('/').pop()] ?? {} : schema;
}

function typeOf(reference = {}) {
  const schema = resolve(reference);
  const type = Array.isArray(schema.type) ? schema.type.join(' | ') : schema.type ?? 'any';
  return schema.format ? `${type} (${schema.format})` : type;
}

function constraints(schema = {}) {
  const notes = schema.description ? [schema.description] : [];
  if (schema.enum) notes.push('One of: ' + schema.enum.filter((choice) => choice !== null).join(', '));
  if (schema.minimum !== undefined) notes.push('Minimum ' + schema.minimum);
  if (schema.maximum !== undefined) notes.push('Maximum ' + schema.maximum);
  if (schema.minLength !== undefined) notes.push('At least ' + schema.minLength + ' characters');
  if (schema.maxLength !== undefined) notes.push('At most ' + schema.maxLength + ' characters');
  return notes.join(' · ');
}

function sample(schema = {}, name = '') {
  if (schema.enum) return schema.enum[0];
  const named = { name: 'Ada Lovelace', title: 'Hello world', password: 'secret-password' };
  if (named[name] && schema.type === 'string') return named[name];
  const formats = { email: 'ada@example.com', uri: 'https://example.com', date: '2026-12-31',
    uuid: '0b6c4a7e-3f1d-4c2a-9e8b-1a2b3c4d5e6f' };
  if (schema.format in formats) return formats[schema.format];
  const type = Array.isArray(schema.type) ? schema.type[0] : schema.type;
  if (type === 'object' || schema.$ref) return {};
  return { integer: schema.minimum ?? 1, number: schema.minimum ?? 1, boolean: true, array: [] }[type] ?? 'text';
}

function highlight(json) {
  const pre = el('pre');
  const pattern = /("(?:\\.|[^"\\])*"(\s*:)?|\b(?:true|false|null)\b|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g;
  let last = 0;
  for (const match of json.matchAll(pattern)) {
    pre.append(json.slice(last, match.index));
    const token = match[0];
    const kind = token.startsWith('"') ? (match[2] ? 'key' : 'str') : /^[tfn]/.test(token) ? 'lit' : 'num';
    pre.append(el('span', token, kind));
    last = match.index + token.length;
  }
  pre.append(json.slice(last));
  return pre;
}

function fieldRows(entries) {
  const list = el('div', undefined, 'fields');
  for (const [name, schema, required, where] of entries) {
    const row = el('div', undefined, 'row');
    const label = el('div');
    label.append(el('code', name));
    if (required) label.append(el('span', 'required', 'req'));
    row.append(label, el('span', (where ? where + ' · ' : '') + typeOf(schema), 'type'));
    const note = constraints(schema);
    if (note) row.append(el('div', note, 'note'));
    list.append(row);
  }
  return list;
}

function renderDoc(method, path, operation) {
  const doc = document.getElementById('doc');
  const title = el('h2', undefined, 'title');
  title.append(methodTag(method, true));
  const text = el('span');
  for (const part of path.split(/(\{[^}]+\})/)) text.append(part.startsWith('{') ? el('span', part, 'param') : part);
  title.append(text);
  doc.replaceChildren(title, el('p', operation.summary ?? '', 'summary'));

  const parameters = operation.parameters ?? [];
  if (parameters.length) {
    doc.append(el('h3', 'Parameters'),
      fieldRows(parameters.map((p) => [p.name, p.schema, p.required, p.in])));
  }
  const body = bodySchema(operation).schema;
  if (body) {
    const required = body.required ?? [];
    doc.append(el('h3', 'Body'), fieldRows(Object.entries(body.properties ?? {})
      .map(([name, schema]) => [name, schema, required.includes(name)])));
  }
  doc.append(el('h3', 'Responses'));
  const list = el('ul', undefined, 'responses');
  for (const [code, response] of Object.entries(operation.responses ?? {})) {
    const resolved = response.$ref ? spec.components?.responses?.[response.$ref.split('/').pop()] ?? {} : response;
    const item = el('li');
    item.append(el('span', code === 'default' ? 'Error' : code, 'status s' + String(code)[0]),
      el('span', resolved.description ?? ''));
    list.append(item);
    const data = resolved.content?.['application/json']?.schema?.properties?.data;
    const shape = resolve(data?.items ?? data);
    const fields = Object.entries(shape?.properties ?? {}).map(([name, schema]) => [name, schema, false]);
    if (fields.length) list.append(fieldRows(fields));
  }
  doc.append(list);
}

function bodySchema(operation) {
  const content = operation.requestBody?.content ?? {};
  const form = content['multipart/form-data']?.schema;
  return form ? { form: true, schema: form } : { form: false, schema: content['application/json']?.schema };
}

function curl(method, url, headers, body) {
  const quote = (value) => "'" + value.replaceAll("'", "'\\''") + "'";
  const parts = ['curl', '-X', method, quote(location.origin + url)];
  for (const [name, value] of Object.entries(headers)) parts.push('-H', quote(name + ': ' + value));
  if (body instanceof FormData) {
    for (const [name, value] of body) parts.push('-F', quote(name + '=' + (value instanceof File ? '@' + value.name : value)));
  } else if (body) parts.push('-d', quote(body));
  return parts.join(' ');
}

function renderConsole(method, path, operation) {
  const panel = document.getElementById('console');
  const url = el('div', undefined, 'url');
  const target = el('span');
  url.append(methodTag(method), target);
  const form = el('form');
  const inputs = [];
  for (const parameter of operation.parameters ?? []) {
    const label = el('label', undefined, 'field');
    label.append(el('code', parameter.name));
    const options = parameter.schema?.enum?.filter((choice) => choice !== null);
    const field = el(options ? 'select' : 'input');
    for (const option of options ? ['', ...options] : []) field.append(el('option', option));
    field.name = parameter.name;
    field.dataset.in = parameter.in;
    field.value = parameter.in === 'path' ? sample(parameter.schema) : '';
    if (!options) field.placeholder = parameter.in === 'path' ? '' : 'optional';
    label.append(field);
    inputs.push(field);
    form.append(label);
  }
  const { form: multipart, schema } = bodySchema(operation);
  let editor = null;
  const formFields = [];
  if (schema && multipart) {
    for (const [name, field] of Object.entries(schema.properties ?? {})) {
      const label = el('label', undefined, 'field');
      label.append(el('code', name));
      const control = el('input');
      control.name = name;
      if (field.format === 'binary') control.type = 'file';
      else control.value = sample(field, name);
      label.append(control);
      formFields.push(control);
      form.append(label);
    }
  } else if (schema) {
    const example = Object.fromEntries(Object.entries(schema.properties ?? {}).map(([n, s]) => [n, sample(s, n)]));
    const label = el('label', undefined, 'field');
    label.append(el('code', 'Body'));
    editor = el('textarea', JSON.stringify(example, null, 2));
    editor.spellcheck = false;
    label.append(editor);
    form.append(label);
  }
  const request = () => {
    let full = path;
    const query = new URLSearchParams();
    const headers = { Accept: 'application/json' };
    for (const field of inputs) {
      if (field.dataset.in === 'path') full = full.replace('{' + field.name + '}', encodeURIComponent(field.value));
      else if (field.value !== '' && field.dataset.in === 'header') headers[field.name] = field.value;
      else if (field.value !== '') query.set(field.name, field.value);
    }
    const token = document.getElementById('token').value.trim();
    if (token) headers.Authorization = 'Bearer ' + token;
    if (editor) headers['Content-Type'] = 'application/json';
    let body = editor?.value;
    if (formFields.length) {
      body = new FormData();
      for (const control of formFields) body.append(control.name, control.files?.[0] ?? control.value);
    }
    return { url: full + (String(query) ? '?' + query : ''), headers, body };
  };
  const refresh = () => { target.textContent = request().url; };
  form.addEventListener('input', refresh);
  form.addEventListener('change', refresh);
  refresh();

  const send = el('button', 'Send request', 'send');
  const copy = el('button', 'Copy as curl', 'ghost');
  copy.type = 'button';
  const actions = el('div', undefined, 'actions');
  actions.append(send, copy);
  form.append(actions);
  const result = el('div', undefined, 'result');

  copy.addEventListener('click', async () => {
    const { url: full, headers, body } = request();
    await navigator.clipboard.writeText(curl(method.toUpperCase(), full, headers, body));
    copy.textContent = 'Copied';
    setTimeout(() => { copy.textContent = 'Copy as curl'; }, 1500);
  });
  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const { url: full, headers, body } = request();
    send.disabled = true;
    const start = performance.now();
    try {
      const response = await fetch(full, { method: method.toUpperCase(), headers, body });
      const raw = await response.text();
      let shown = raw;
      try { shown = JSON.stringify(JSON.parse(raw), null, 2); } catch { /* not JSON */ }
      const head = el('div', undefined, 'result-head');
      head.append(el('span', `${response.status} ${response.statusText}`, 'status s' + String(response.status)[0]),
        el('span', Math.round(performance.now() - start) + ' ms'), el('span', new Blob([raw]).size + ' B'));
      result.replaceChildren(head, shown ? highlight(shown) : el('pre', 'No content', 'empty'));
    } catch (error) {
      result.replaceChildren(el('p', error.message, 'empty'));
    } finally {
      send.disabled = false;
    }
  });
  panel.replaceChildren(el('h3', 'Try it'), url, form, result);
}

function select(method, path, button) {
  nav.querySelector('[aria-current]')?.removeAttribute('aria-current');
  button.setAttribute('aria-current', 'true');
  const operation = spec.paths[path][method];
  renderDoc(method, path, operation);
  renderConsole(method, path, operation);
  history.replaceState(null, '', '#' + encodeURIComponent(method + ' ' + path));
}

function buildNav() {
  const groups = new Map();
  for (const [path, item] of Object.entries(spec.paths)) {
    const name = path.split('/').filter((part) => part && !/^v\d+$/.test(part))[0] ?? 'root';
    for (const method of METHODS.filter((m) => item[m])) {
      if (!groups.has(name)) groups.set(name, []);
      groups.get(name).push([method, path, item[method]]);
    }
  }
  const buttons = [];
  for (const [name, operations] of groups) {
    const group = el('div', undefined, 'group');
    const toggle = el('button', name);
    toggle.addEventListener('click', () => group.classList.toggle('closed'));
    const items = el('div', undefined, 'items');
    for (const [method, path, operation] of operations) {
      const button = el('button', undefined, 'item');
      button.title = operation.summary ?? path;
      button.dataset.search = (method + ' ' + path + ' ' + (operation.summary ?? '')).toLowerCase();
      button.dataset.key = method + ' ' + path;
      button.append(methodTag(method), el('span', path.replace(/^\/v\d+/, '')));
      button.addEventListener('click', () => select(method, path, button));
      items.append(button);
      buttons.push(button);
    }
    group.append(toggle, items);
    nav.append(group);
  }
  document.getElementById('search').addEventListener('input', (event) => {
    const term = event.target.value.toLowerCase().trim();
    for (const button of buttons) button.hidden = term !== '' && !button.dataset.search.includes(term);
    for (const group of nav.children) group.hidden = [...group.querySelectorAll('.item')].every((b) => b.hidden);
  });
  return buttons;
}

fetch('/openapi.json').then((response) => response.json()).then((document_) => {
  spec = document_;
  document.getElementById('title').textContent = spec.info.title;
  document.getElementById('version').textContent = 'v' + spec.info.version;
  document.title = spec.info.title + ' · API docs';
  const buttons = buildNav();
  const wanted = decodeURIComponent(location.hash.slice(1));
  const first = buttons.find((button) => button.dataset.key === wanted) ?? buttons[0];
  if (first) first.click();
  else document.getElementById('doc').replaceChildren(el('p', 'No routes yet: orbel make resource writes those of a domain.', 'empty'));
}).catch((error) => {
  document.getElementById('doc').replaceChildren(el('p', 'Cannot load /openapi.json: ' + error.message, 'empty'));
});
