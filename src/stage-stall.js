const button = document.querySelector('#open-session');
const message = document.querySelector('#message');

button.addEventListener('click', async () => {
  button.disabled = true;
  try {
    const result = await window.__TAURI__.core.invoke('open_stage_stall_notice');
    message.textContent = result.next_action_text;
  } catch {
    message.textContent = 'セッション画面を開けませんでした。';
  }
});
