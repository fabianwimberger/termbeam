import { readBarcodes, prepareZXingModule } from './vendor/zxing-reader.js';
import {
  Receiver,
  PUSH_ACCEPTED,
  PUSH_DUPLICATE,
  PUSH_SESSION_MISMATCH,
  PUSH_INCONSISTENT,
  toHex,
} from './protocol.js';

const $ = (id) => document.getElementById(id);

const video = $('video');
const viewport = $('viewport');
const startButton = $('start-button');
const resetButton = $('reset-button');
const photoInput = $('photo-input');
const statusEl = $('status');
const progressFill = $('progress-fill');
const progressOverlay = $('progress-overlay');
const progressOverlayText = $('progress-overlay-text');
const encryptionBadge = $('encryption-badge');
const passwordInput = $('password');
const decryptButton = $('decrypt-button');
const resultCard = $('result-card');
const resultMeta = $('result-meta');
const resultPreview = $('result-preview');
const downloadButton = $('download-button');
const copyButton = $('copy-button');
const copyStatus = $('copy-status');

const canvas = document.createElement('canvas');
const context = canvas.getContext('2d', { willReadFrequently: true });
const MAX_SCAN_SIDE = 1280;
const READER_OPTIONS = {
  formats: ['Aztec', 'QRCode'],
  tryHarder: true,
  tryRotate: true,
  tryInvert: true,
  maxNumberOfSymbols: 4,
  textMode: 'Plain',
  characterSet: 'ISO8859_1',
};

let receiver = new Receiver();
let stream = null;
let scanTimer = null;
let scanning = false;
let running = false;
let finished = false;
let finishing = false;
let lastResult = null;
let lastResultText = null;
let lastResultName = 'termbeam.txt';
let warnedMismatch = false;
let zxingPromise = null;

const CRYPTO_REQUIRED_MESSAGE =
  'Decoding requires WebCrypto, which browsers only provide on HTTPS (or localhost). Reopen this page over HTTPS.';

function hasWebCrypto() {
  return Boolean(globalThis.crypto?.subtle);
}

function requireWebCrypto() {
  if (hasWebCrypto()) return true;
  setStatus(CRYPTO_REQUIRED_MESSAGE, 'error');
  return false;
}

function setStatus(text, kind = '') {
  statusEl.textContent = text;
  statusEl.className = `status${kind ? ` ${kind}` : ''}`;
}

function updateProgress() {
  const progress = receiver.progress();
  const ratio = progress.k > 0 ? progress.solved / progress.k : 0;
  progressFill.style.width = `${Math.round(ratio * 100)}%`;
  progressFill.classList.toggle('done', progress.k > 0 && progress.solved === progress.k);
  if (progress.k > 0) {
    progressOverlay.hidden = false;
    progressOverlayText.textContent = `${progress.solved} / ${progress.k}`;
  } else {
    progressOverlay.hidden = true;
  }
  if (receiver.isEncrypted()) {
    encryptionBadge.hidden = false;
  }
}

function resetSession(options = {}) {
  receiver = new Receiver();
  finished = false;
  lastResult = null;
  lastResultText = null;
  warnedMismatch = false;
  resultCard.hidden = true;
  resultCard.classList.remove('encrypted-wait');
  decryptButton.hidden = true;
  decryptButton.disabled = false;
  encryptionBadge.hidden = true;
  copyButton.hidden = true;
  copyStatus.textContent = '';
  progressFill.style.width = '0';
  progressFill.classList.remove('done');
  progressOverlay.hidden = true;
  resetButton.hidden = true;
  if (!options.keepStatus) {
    setStatus(stream ? 'Scanning… point the camera at the terminal code.' : 'Idle. Start the camera or choose a photo.');
  }
  if (stream && !running) {
    running = true;
    scheduleScan();
  }
}

function stopCamera() {
  running = false;
  if (scanTimer) {
    clearTimeout(scanTimer);
    scanTimer = null;
  }
  if (stream) {
    for (const track of stream.getTracks()) track.stop();
    stream = null;
  }
  video.srcObject = null;
  viewport.classList.remove('active');
  startButton.textContent = 'Start camera';
}

async function startCamera() {
  if (!requireWebCrypto()) return;
  if (!navigator.mediaDevices?.getUserMedia) {
    setStatus('Camera access is not available in this browser. Use "Use photo" instead.', 'error');
    return;
  }
  setStatus('Starting camera…');
  startButton.disabled = true;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: false,
      video: {
        facingMode: { ideal: 'environment' },
        width: { ideal: 1920 },
        height: { ideal: 1080 },
      },
    });
    video.srcObject = stream;
    await video.play();
    viewport.classList.add('active');
    startButton.textContent = 'Stop camera';
    if (finished) {
      resetSession({ keepStatus: true });
    }
    running = true;
    setStatus(
      receiver.isEncrypted()
        ? 'Scanning… enter the passphrase for the encrypted transfer.'
        : 'Scanning… point the camera at the terminal code.',
    );
    scheduleScan();
  } catch (err) {
    stopCamera();
    const message = err?.name === 'NotAllowedError'
      ? 'Camera permission was denied. Allow camera access or use "Use photo".'
      : `Could not start camera: ${err?.message || err}`;
    setStatus(message, 'error');
  } finally {
    startButton.disabled = false;
  }
}

function scheduleScan() {
  if (!running) return;
  if (scanTimer) clearTimeout(scanTimer);
  scanTimer = setTimeout(scanFrame, 45);
}

function drawSource(source, width, height) {
  const scale = Math.min(1, MAX_SCAN_SIDE / Math.max(width, height));
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  context.drawImage(source, 0, 0, canvas.width, canvas.height);
  return context.getImageData(0, 0, canvas.width, canvas.height);
}

function ensureZXing() {
  if (!zxingPromise) {
    zxingPromise = (async () => {
      await prepareZXingModule({
        overrides: {
          locateFile: (path) =>
            path.endsWith('.wasm')
              ? new URL('./vendor/zxing_reader.wasm', import.meta.url).href
              : path,
        },
        fireImmediately: true,
      });
    })().catch((err) => {
      zxingPromise = null;
      throw err;
    });
  }
  return zxingPromise;
}

async function decodeImageData(imageData) {
  if (!requireWebCrypto()) return [];
  await ensureZXing();
  try {
    return await readBarcodes(imageData, READER_OPTIONS);
  } catch {
    return [];
  }
}

async function scanFrame() {
  scanTimer = null;
  if (!running) return;
  if (!requireWebCrypto()) {
    pauseForResult();
    return;
  }
  if (scanning) {
    scheduleScan();
    return;
  }
  if (video.readyState < 2 || video.videoWidth === 0) {
    scheduleScan();
    return;
  }
  scanning = true;
  try {
    const imageData = drawSource(video, video.videoWidth, video.videoHeight);
    const results = await decodeImageData(imageData);
    for (const result of results) {
      const bytes = resultBytes(result);
      if (bytes.length > 0) {
        handleFrameBytes(bytes);
        if (finished || receiver.isComplete()) break;
      }
    }
  } catch {
    // Transient camera/frame error: keep scanning.
  } finally {
    scanning = false;
    if (running && !finished) scheduleScan();
  }
}

function resultBytes(result) {
  if (result?.bytes && result.bytes.length > 0) return result.bytes;
  const text = result?.text ?? '';
  const bytes = new Uint8Array(text.length);
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code > 0xff) return new Uint8Array(0);
    bytes[i] = code;
  }
  return bytes;
}

function handleFrameBytes(bytes) {
  if (finished) return;
  const code = receiver.push(bytes);
  if (code === PUSH_ACCEPTED || code === PUSH_DUPLICATE) {
    updateProgress();
    const progress = receiver.progress();
    if (code === PUSH_ACCEPTED) {
      resetButton.hidden = false;
      if (!finished) {
        if (receiver.isEncrypted()) {
          setStatus(`Encrypted transfer: solved ${progress.solved} / ${progress.k} blocks.`);
        } else {
          setStatus(`Receiving… solved ${progress.solved} / ${progress.k} blocks.`);
        }
      }
    }
    if (receiver.isComplete()) {
      pauseForResult();
      handleComplete();
    }
    return;
  }
  if (code === PUSH_SESSION_MISMATCH || code === PUSH_INCONSISTENT) {
    if (!warnedMismatch) {
      warnedMismatch = true;
      resetButton.hidden = false;
      const text = code === PUSH_SESSION_MISMATCH
        ? 'A frame from a different transfer was scanned. Tap "Start over" to receive the new transfer.'
        : 'Frame parameters do not match this transfer. Tap "Start over" to begin again.';
      setStatus(text, 'warn');
    }
  }
  // PUSH_INVALID: corrupt or partial frame, keep scanning silently.
}

async function handleComplete() {
  if (finished || finishing) return;
  updateProgress();
  resetButton.hidden = false;
  pauseForResult();
  if (receiver.isEncrypted()) {
    if (!passwordInput.value) {
      setStatus('Transfer complete. Enter the passphrase to decrypt.', 'warn');
      decryptButton.hidden = false;
      resultCard.hidden = true;
      passwordInput.focus();
      return;
    }
  }
  await finishAndShow();
}

function pauseForResult() {
  running = false;
  if (scanTimer) {
    clearTimeout(scanTimer);
    scanTimer = null;
  }
}

async function finishAndShow() {
  if (finishing) return;
  if (!requireWebCrypto()) return;
  if (!receiver.isComplete()) return;
  finishing = true;
  decryptButton.disabled = true;
  try {
    setStatus(receiver.isEncrypted() ? 'Decrypting…' : 'Verifying…');
    const plain = await receiver.finish(passwordInput.value);
    if (!plain) return;
    finished = true;
    pauseForResult();
    decryptButton.hidden = true;
    showResult(plain);
  } catch (err) {
    if (err?.code === 'PASSWORD_REQUIRED') {
      setStatus('Transfer complete. Enter the passphrase to decrypt.', 'warn');
      decryptButton.hidden = false;
      resultCard.hidden = true;
      passwordInput.focus();
    } else if (err?.code === 'DECRYPT_FAILED') {
      setStatus('Wrong passphrase (or the transfer was altered). Try again.', 'error');
      decryptButton.hidden = false;
      resultCard.hidden = true;
      passwordInput.focus();
      passwordInput.select();
    } else if (err?.code === 'HASH_MISMATCH') {
      setStatus('Transfer data does not match its checksum. Start over and scan again.', 'error');
    } else {
      setStatus(`Could not decode transfer: ${err?.message || err}`, 'error');
    }
  } finally {
    finishing = false;
    decryptButton.disabled = false;
  }
}

function showResult(bytes) {
  lastResult = bytes;
  const stamp = new Date().toISOString().replace(/[-:]/g, '').replace(/\..*/, '');
  let text = null;
  try {
    text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    text = null;
  }
  lastResultName = text === null ? `termbeam-${stamp}.bin` : `termbeam-${stamp}.txt`;
  resultCard.hidden = false;
  resultCard.classList.toggle('encrypted-wait', false);
  const bytesLabel = bytes.length === 1 ? '1 byte' : `${bytes.length} bytes`;
  resultMeta.textContent = receiver.isEncrypted() ? `${bytesLabel} · decrypted` : bytesLabel;
  if (text !== null) {
    lastResultText = text;
    const maxPreview = 64 * 1024;
    resultPreview.textContent =
      text.length > maxPreview
        ? `${text.slice(0, maxPreview)}\n\n[preview truncated]`
        : text;
    downloadButton.textContent = 'Download .txt';
    copyButton.hidden = false;
  } else {
    lastResultText = null;
    resultPreview.textContent = `Binary data (${bytesLabel})\n\n${toHex(bytes.slice(0, 512))}${bytes.length > 512 ? ' …' : ''}`;
    downloadButton.textContent = 'Download .bin';
    copyButton.hidden = true;
  }
  progressFill.style.width = '100%';
  progressFill.classList.add('done');
  setStatus(`Transfer complete: ${bytesLabel} recovered and verified.`, 'ok');
  resultCard.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
}

async function decodePhoto(file) {
  if (!requireWebCrypto()) {
    photoInput.value = '';
    return;
  }
  try {
    setStatus('Decoding photo…');
    const bitmap = await createImageBitmap(file);
    const imageData = drawSource(bitmap, bitmap.width, bitmap.height);
    bitmap.close();
    const results = await decodeImageData(imageData);
    if (results.length === 0) {
      setStatus('No Aztec or QR code found in the photo. Try a sharper, brighter shot.', 'warn');
      return;
    }
    for (const result of results) {
      const bytes = resultBytes(result);
      if (bytes.length > 0) {
        handleFrameBytes(bytes);
        if (finished || receiver.isComplete()) break;
      }
    }
    if (!finished && receiver.progress().framesSeen === 0) {
      setStatus('The code in the photo is not a valid termbeam frame.', 'warn');
    }
  } catch (err) {
    setStatus(`Could not read photo: ${err?.message || err}`, 'error');
  } finally {
    photoInput.value = '';
  }
}

startButton.addEventListener('click', () => {
  if (stream) {
    stopCamera();
    setStatus('Camera stopped. Start it again or choose a photo.');
  } else {
    startCamera();
  }
});

resetButton.addEventListener('click', () => {
  resetSession();
  if (!stream) startCamera();
});

decryptButton.addEventListener('click', finishAndShow);
passwordInput.addEventListener('keydown', (event) => {
  if (event.key === 'Enter' && receiver.isComplete()) {
    event.preventDefault();
    finishAndShow();
  }
});

downloadButton.addEventListener('click', () => {
  if (!lastResult) return;
  const blob = new Blob([lastResult], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = lastResultName;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
});

copyButton.addEventListener('click', async () => {
  if (lastResultText === null) return;
  try {
    await navigator.clipboard.writeText(lastResultText);
    copyStatus.textContent = 'Copied to clipboard.';
  } catch {
    copyStatus.textContent = 'Clipboard access was blocked; select the preview to copy it.';
  }
});

photoInput.addEventListener('change', () => {
  const file = photoInput.files?.[0];
  if (file) decodePhoto(file);
});

if (hasWebCrypto()) {
  setStatus('Idle. Start the camera or choose a photo.');
} else {
  requireWebCrypto();
}
