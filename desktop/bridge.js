/*
 * KORXIA — pont entre SCHÉMALIO (HTML livré tel quel) et l'application de bureau.
 * Injecté par l'application AVANT le chargement de la page. Le fichier HTML n'est jamais modifié.
 *
 * Étape S1 (sans licence) :
 *  - signale à SCHÉMALIO qu'il tourne dans l'application (window.KORXIA_DESKTOP, mode « preview ») ;
 *  - remplace le téléchargement façon navigateur par une vraie fenêtre « Enregistrer sous » ;
 *  - fournit le lecteur PDF embarqué (hors ligne), que SCHÉMALIO utilise s'il est déjà présent.
 */
(function () {
  'use strict';
  if (window.__KORXIA_BRIDGE__) return;
  window.__KORXIA_BRIDGE__ = true;

  // Mode « preview » : SCHÉMALIO garde son fonctionnement actuel sans licence.
  // La licence (mode « production ») arrive à l'étape S2.
  window.KORXIA_DESKTOP = Object.freeze({ mode: 'preview', platform: 'desktop', bridge: 'S1' });

  function invoke(cmd, payload, options) {
    return window.__TAURI_INTERNALS__.invoke(cmd, payload, options);
  }

  // --- Petit message en bas de fenêtre -----------------------------------
  function toast(text, isError) {
    const box = document.createElement('div');
    box.setAttribute('role', 'status');
    box.textContent = text;
    box.style.cssText = 'position:fixed;left:50%;bottom:24px;transform:translateX(-50%);z-index:2147483647;' +
      'max-width:80vw;padding:12px 18px;border-radius:10px;font:14px/1.4 system-ui,sans-serif;' +
      'box-shadow:0 8px 24px rgba(0,0,0,.18);color:#fff;background:' + (isError ? '#B42318' : '#071A50');
    document.body.appendChild(box);
    setTimeout(() => box.remove(), isError ? 7000 : 4000);
  }

  // --- « Enregistrer sous » à la place du téléchargement du navigateur ------
  // SCHÉMALIO crée un lien <a download="nom.pdf" href="blob:..."> puis le clique.
  async function saveBlobLink(href, name) {
    try {
      const data = new Uint8Array(await (await fetch(href)).arrayBuffer());
      const saved = await invoke('save_file', data, { headers: { 'x-file-name': encodeURIComponent(name || 'document') } });
      if (saved) toast('Enregistré : ' + saved);
    } catch (err) {
      toast('Enregistrement impossible : ' + (err && err.message ? err.message : err), true);
    }
  }
  function isDownloadLink(a) {
    return a && a.hasAttribute('download') && /^(blob:|data:)/.test(a.href || '');
  }
  const nativeClick = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function () {
    if (isDownloadLink(this)) { saveBlobLink(this.href, this.getAttribute('download')); return; }
    return nativeClick.call(this);
  };
  // Liens de téléchargement cliqués à la souris.
  document.addEventListener('click', function (event) {
    const a = event.target && event.target.closest ? event.target.closest('a[download]') : null;
    if (isDownloadLink(a)) { event.preventDefault(); saveBlobLink(a.href, a.getAttribute('download')); }
  }, true);

  // --- Lecteur PDF embarqué (aucune connexion Internet nécessaire) ----------
  function loadPdfEngine() {
    if (window.pdfjsLib) return;
    const script = document.createElement('script');
    script.src = 'korxia/pdf.min.js';
    script.onload = function () {
      if (window.pdfjsLib) window.pdfjsLib.GlobalWorkerOptions.workerSrc = 'korxia/pdf.worker.min.js';
    };
    document.head.appendChild(script);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', loadPdfEngine);
  else loadPdfEngine();
})();
