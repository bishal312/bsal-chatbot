(() => {
  // Short DOM helpers keep the UI code easy to read; state is held inside this closure.
  const $ = (selector) => document.querySelector(selector);
  const list = $('#conversation-list');
  const messages = $('#messages');
  const welcome = $('#welcome');
  const scroll = $('#chat-scroll');
  const input = $('#message-input');
  const form = $('#composer');
  const sendButton = $('#send-button');
  let currentId = null;
  let busy = false;
  let toastTimer;

  function toast(text) {
    const element = $('#toast');
    element.textContent = text;
    element.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => element.classList.remove('show'), 2400);
  }

  async function request(url, options = {}) {
    // Every API call passes through this function so errors have a consistent format.
    const response = await fetch(url, options);
    if (!response.ok) {
      let message = `Request failed (${response.status})`;
      try { message = (await response.json()).error || message; } catch (_) {}
      throw new Error(message);
    }
    return response.status === 204 ? null : response.json();
  }

  function escapeText(text) {
    return text.replace(/[&<>"']/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[character]));
  }

  function formatMessage(text) {
    // Keep rendering safe while giving plain-text answers readable paragraph breaks.
    return escapeText(text).replace(/\n/g, '<br>');
  }

  function addMessage(role, content, options = {}) {
    const row = document.createElement('article');
    row.className = `message ${role}${options.error ? ' error' : ''}`;
    const avatar = document.createElement('div');
    avatar.className = 'message-avatar';
    avatar.textContent = role === 'user' ? 'Y' : '✳';
    const body = document.createElement('div');
    body.className = 'message-body';
    const text = document.createElement('div');
    text.className = 'message-content';
    text.innerHTML = formatMessage(content);
    body.append(text);
    if (!options.streaming) {
      const time = document.createElement('div');
      time.className = 'message-time';
      time.textContent = options.time || 'Just now';
      body.append(time);
    }
    row.append(avatar, body);
    messages.append(row);
    welcome.hidden = true;
    scrollToBottom();
    return { row, text };
  }

  function scrollToBottom() { scroll.scrollTop = scroll.scrollHeight; }

  function displayTime(value) {
    if (!value) return '';
    const date = new Date(value);
    const now = new Date();
    if (date.toDateString() === now.toDateString()) return date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
  }

  async function refreshConversations() {
    // Rebuild the sidebar after create, delete, or open operations.
    const conversations = await request('/api/conversations');
    list.replaceChildren();
    $('#chat-count').textContent = conversations.length ? conversations.length : '';
    for (const conversation of conversations) {
      const item = document.createElement('button');
      item.type = 'button';
      item.className = `conversation-item${conversation.id === currentId ? ' active' : ''}`;
      item.title = conversation.title;
      const icon = document.createElement('span');
      icon.className = 'item-icon';
      icon.textContent = '◷';
      const title = document.createElement('span');
      title.textContent = conversation.title || 'New chat';
      const remove = document.createElement('span');
      remove.className = 'delete-chat';
      remove.textContent = '×';
      remove.title = 'Delete conversation';
      remove.setAttribute('role', 'button');
      remove.setAttribute('aria-label', `Delete ${conversation.title}`);
      remove.addEventListener('click', async (event) => {
        event.stopPropagation();
        try {
          await request(`/api/conversations/${conversation.id}`, { method: 'DELETE' });
          if (currentId === conversation.id) await newConversation();
          else await refreshConversations();
        } catch (error) { toast(error.message); }
      });
      item.append(icon, title, remove);
      item.addEventListener('click', () => openConversation(conversation.id));
      list.append(item);
    }
  }

  async function openConversation(id) {
    if (busy) return;
    try {
      const conversation = await request(`/api/conversations/${id}`);
      currentId = conversation.id;
      messages.replaceChildren();
      welcome.hidden = conversation.messages.length > 0;
      for (const message of conversation.messages) {
        addMessage(message.role.toLowerCase(), message.content, { time: displayTime(message.created_at) });
      }
      await refreshConversations();
      $('#sidebar').classList.remove('open');
      scrollToBottom();
    } catch (error) { toast(error.message); }
  }

  async function newConversation() {
    if (busy) return;
    try {
      const conversation = await request('/api/conversations', { method: 'POST' });
      currentId = conversation.id;
      messages.replaceChildren();
      welcome.hidden = false;
      input.focus();
      await refreshConversations();
      $('#sidebar').classList.remove('open');
    } catch (error) { toast(error.message); }
  }

  async function streamReply(content, target) {
    // SSE sends generated text as small delta events, then a final done or error event.
    const response = await fetch(`/api/conversations/${currentId}/messages/stream`, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'Accept': 'text/event-stream' },
      body: JSON.stringify({ content })
    });
    if (!response.ok) {
      let message = `Request failed (${response.status})`;
      try { message = (await response.json()).error || message; } catch (_) {}
      throw new Error(message);
    }
    if (!response.body) throw new Error('Streaming is not supported by this browser.');
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    let fullText = '';
    let eventName = 'message';
    let complete = false;
    while (true) {
      const { value, done } = await reader.read();
      buffer += decoder.decode(value || new Uint8Array(), { stream: !done }).replace(/\r\n/g, '\n');
      const chunks = buffer.split('\n\n');
      buffer = chunks.pop() || '';
      for (const chunk of chunks) {
        let data = '';
        eventName = 'message';
        for (const line of chunk.split('\n')) {
          if (line.startsWith('event:')) eventName = line.slice(6).trim();
          else if (line.startsWith('data:')) data += (data ? '\n' : '') + line.slice(5).trimStart();
        }
        if (!data) continue;
        let payload = {};
        try { payload = JSON.parse(data); } catch (_) {}
        if (eventName === 'delta') {
          fullText += payload.text || '';
          target.text.innerHTML = formatMessage(fullText);
          scrollToBottom();
        } else if (eventName === 'error') {
          throw new Error(payload.error || 'The assistant could not respond.');
        } else if (eventName === 'done') complete = true;
      }
      if (done) break;
    }
    if (!complete) throw new Error('The response stream ended unexpectedly.');
    if (!fullText) target.text.textContent = 'I couldn’t create a response. Please try again.';
    const time = document.createElement('div');
    time.className = 'message-time';
    time.textContent = 'Just now';
    target.row.querySelector('.message-body').append(time);
  }

  async function sendMessage(raw) {
    const content = raw.trim();
    if (!content || busy) return;
    busy = true;
    sendButton.disabled = true;
    input.disabled = true;
    input.value = '';
    resizeInput();
    if (!currentId) {
      try {
        const conversation = await request('/api/conversations', { method: 'POST' });
        currentId = conversation.id;
      } catch (error) {
        input.value = content;
        toast(error.message);
        busy = false; sendButton.disabled = false; input.disabled = false;
        return;
      }
    }
    welcome.hidden = true;
    addMessage('user', content);
    const target = addMessage('assistant', '', { streaming: true });
    target.text.innerHTML = '<span class="typing" aria-label="Thinking"><i></i><i></i><i></i></span>';
    try {
      await streamReply(content, target);
      await refreshConversations();
    } catch (error) {
      target.row.classList.add('error');
      target.text.textContent = error.message;
      const time = document.createElement('div');
      time.className = 'message-time'; time.textContent = 'Could not complete';
      target.row.querySelector('.message-body').append(time);
      toast('Your message couldn’t be sent. Check the connection and try again.');
    } finally {
      busy = false; sendButton.disabled = false; input.disabled = false; input.focus();
    }
  }

  function resizeInput() {
    input.style.height = 'auto';
    input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
    $('#char-count').textContent = input.value.length > 7000 ? `${input.value.length.toLocaleString()} / 8,000` : '';
  }

  form.addEventListener('submit', (event) => { event.preventDefault(); sendMessage(input.value); });
  input.addEventListener('input', resizeInput);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); form.requestSubmit(); }
  });
  $('#new-chat').addEventListener('click', newConversation);
  $('#mobile-menu').addEventListener('click', () => $('#sidebar').classList.toggle('open'));
  $('#share-button').addEventListener('click', async () => {
    if (!currentId) { toast('Start a conversation before sharing.'); return; }
    try { await navigator.clipboard.writeText(window.location.origin); toast('Link copied to clipboard.'); }
    catch (_) { toast('Could not access the clipboard.'); }
  });
  document.querySelectorAll('.suggestion').forEach((button) => button.addEventListener('click', () => {
    input.value = button.dataset.prompt || '';
    resizeInput();
    sendMessage(input.value);
  }));
  document.addEventListener('keydown', (event) => {
    if (event.key.toLowerCase() === 'n' && !event.ctrlKey && !event.metaKey && document.activeElement !== input && document.activeElement.tagName !== 'TEXTAREA' && document.activeElement.tagName !== 'INPUT') newConversation();
  });

  refreshConversations().catch(() => toast('Could not load conversation history.'));
})();
