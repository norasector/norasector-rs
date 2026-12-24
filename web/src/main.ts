import './app.css';
import App from './App.svelte';
import { mount } from 'svelte';
import { configureRegion } from './lib/api/systems';

async function start() {
  try {
    await configureRegion();
  } catch (error) {
    console.error('Region unavailable', error);
    const root = document.getElementById('app')!;
    root.textContent = 'Could not load the radio catalog. ';
    const retry = document.createElement('button');
    retry.textContent = 'Try again';
    retry.onclick = () => location.reload();
    root.append(retry);
    return;
  }
  return mount(App, { target: document.getElementById('app')! });
}

export default start();
