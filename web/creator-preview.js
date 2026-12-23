const settings = { scene: 1, night: false, dynamic: false };
const errorText = e => String(e?.message || e);
const progressSteps = new Set([
  'preparing', 'sky', 'effects', 'materials', 'textures', 'geometry', 'rig', 'finishing', 'warming',
]);

function readProgress(progress) {
  if (!progressSteps.has(progress?.step)) return undefined;
  const { step, done, total } = progress;
  if (!Number.isSafeInteger(done) || !Number.isSafeInteger(total) || total <= 0 || done < 0 || done > total) {
    return { step };
  }
  return { step, done, total };
}

function sameProgress(a, b) {
  return a?.step === b?.step && a?.done === b?.done && a?.total === b?.total;
}

export function previewLook({ appearance, edits, lang }, outfit, job, showJobWeapon = true) {
  const look = { appearance, edits, lang, outfit };
  if (outfit === 'job') {
    look.job = Number(job);
    look.show_job_weapon = showJobWeapon;
  }
  return look;
}

// The worker resolves one look at a time. Visual settings bypass that queue.
export function previewUpdates(request, status, delay = 80) {
  const view = { ...settings };
  let visible = false, disposed = false, revision = 0;
  let wanted, resolved, problem, timer, pending = false;
  let index, setter, sentIndex, frame, rendererError, reported;

  function report() {
    if (!visible) return;
    let { model, detail, decor, modelProgress, decorProgress } = frame;
    if (rendererError !== undefined) {
      model = 'error';
      detail = rendererError;
      decor = undefined;
    } else if (problem && problem.look === wanted) {
      model = 'error';
      detail = problem.detail;
    } else if (!setter || wanted !== resolved) {
      model = 'loading';
      detail = '';
      modelProgress = undefined;
    }
    if (model !== 'loading') modelProgress = undefined;
    if (decor !== 'loading') decorProgress = undefined;
    if (reported?.model === model && reported.detail === detail && reported.decor === decor
      && sameProgress(reported.modelProgress, modelProgress)
      && sameProgress(reported.decorProgress, decorProgress)) return;
    reported = { model, detail, decor, modelProgress, decorProgress };
    if (modelProgress || decorProgress) status(model, detail, decor, { modelProgress, decorProgress });
    else status(model, detail, decor);
  }

  function publish() {
    if (!visible || !setter) return;
    const message = { ...view, revision: ++revision };
    if (index && index !== sentIndex) {
      message.index = index;
      frame.model = 'loading';
      frame.detail = '';
      frame.modelProgress = undefined;
    }
    rendererError = undefined;
    try {
      setter(message);
      sentIndex = index;
    } catch (e) {
      rendererError = errorText(e);
    }
    report();
  }

  function schedule() {
    clearTimeout(timer);
    if (visible && !pending && wanted && wanted !== resolved) timer = setTimeout(resolve, delay);
  }

  async function resolve() {
    const look = wanted;
    pending = true;
    problem = undefined;
    report();
    try {
      const result = await request({ op: 'preview', ...look.draft });
      if (disposed || look !== wanted) return;
      if (typeof result?.index !== 'string' || !result.index) throw Error('Empty model index');
      resolved = look;
      index = result.index;
      publish();
    } catch (e) {
      if (!disposed && look === wanted) problem = { look, detail: errorText(e) };
    } finally {
      pending = false;
      if (look !== wanted) schedule();
      report();
    }
  }

  function close() {
    visible = false;
    setter = sentIndex = undefined;
    clearTimeout(timer);
  }

  return {
    look(draft) {
      const key = JSON.stringify(draft);
      if (disposed || wanted?.key === key) return;
      wanted = { draft, key };
      schedule();
      report();
    },
    invalidate() {
      // The same appearance can now resolve to different models and textures.
      // Ignore the old worker reply, including a reply still in flight.
      wanted = resolved = index = sentIndex = problem = undefined;
      clearTimeout(timer);
    },
    view(change) {
      if (frame && ((change.scene !== undefined && change.scene !== view.scene) || (change.night !== undefined && change.night !== view.night))) {
        frame.decor = 'loading';
        frame.decorProgress = undefined;
      }
      Object.assign(view, change);
      publish();
    },
    open() {
      if (disposed) return;
      visible = true;
      problem = rendererError = reported = undefined;
      frame = { model: 'loading', detail: '', decor: 'loading' };
      schedule();
      report();
    },
    connect(send) {
      if (!visible) return;
      setter = send;
      publish();
    },
    frameStatus(model, detail, decor, appliedRevision, modelProgress, decorProgress) {
      if (!visible || appliedRevision !== revision) return;
      frame = {
        model, detail, decor,
        modelProgress: readProgress(modelProgress),
        decorProgress: readProgress(decorProgress),
      };
      report();
    },
    frameError(detail) {
      if (!visible) return;
      rendererError = detail;
      report();
    },
    close,
    dispose() {
      close();
      disposed = true;
      wanted = resolved = index = problem = undefined;
    },
  };
}

export function mountPreview(container, module, title, read, request, status, closeDialog) {
  const updates = previewUpdates(request, status);
  let current, disposed = false;

  function close() {
    updates.close();
    if (current) {
      delete current.xivPreviewBridge;
      current.remove();
      current = undefined;
    }
  }

  return {
    look: updates.look,
    view: updates.view,
    invalidate() {
      close();
      updates.invalidate();
    },
    setVisible(visible) {
      if (disposed) return;
      if (!visible) { close(); return; }
      if (current) return;
      updates.open();
      const iframe = document.createElement('iframe');
      current = iframe;
      const currentOnly = callback => (...args) => current === iframe && callback(...args);
      iframe.title = title;
      iframe.xivPreviewBridge = {
        module,
        read: path => current === iframe ? read(path) : Promise.resolve(null),
        connect: currentOnly(updates.connect),
        status: currentOnly(updates.frameStatus),
        error: currentOnly(updates.frameError),
        close: currentOnly(closeDialog),
      };
      const script = new URL('./creator-preview.js', import.meta.url);
      iframe.srcdoc = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
        <style>html,body{width:100%;height:100%;margin:0;overflow:hidden;background:#17191e}canvas{display:block;width:100%;height:100%;touch-action:none}</style>
        <canvas id="xivsim" tabindex="0"></canvas><script type="module" src="${script.href}"></script>`;
      container.append(iframe);
    },
    dispose() {
      disposed = true;
      close();
      updates.dispose();
    },
  };
}

// This iframe has its own window. The model loader checks xivGameReady
// before requesting any mesh, even when the studio already reads the files.
export function connectPreviewFiles(target, bridge) {
  target.xivCreatorPreview = true;
  target.xivReadGame = bridge.read;
  target.xivGameReady = typeof bridge.read === 'function';
  target.xivPreviewStatus = bridge.status;
}

async function startFrame(bridge) {
  connectPreviewFiles(window, bridge);
  window.addEventListener('keydown', e => {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopImmediatePropagation();
    bridge.close();
  }, { capture: true });
  try {
    const { default: init, web_preview_set } = await import('./pkg/xivsim.js');
    if (typeof web_preview_set !== 'function') throw Error('Missing preview renderer');
    try {
      await init({ module_or_path: bridge.module });
    } catch (e) {
      // Winit hands control to the browser event loop with this exception.
      if (!String(e).includes('Using exceptions for control flow')) throw e;
    }
    bridge.connect(message => web_preview_set(JSON.stringify(message)));
  } catch (e) {
    bridge.error(errorText(e));
  }
}

if (typeof window !== 'undefined' && window.frameElement?.xivPreviewBridge) {
  startFrame(window.frameElement.xivPreviewBridge);
}
