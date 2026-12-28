// Shows an SVG: fitted into the window, zoomed and moved, by the rules that `placement.rs`
// has for pictures of pixels. The app tells it what to show (`show`), and is told what came
// of that and where the picture is. Nothing here comes from the SVG, which is only an image.
'use strict';
const svgPage = (() => {
  const MOST = 32, LEAST = 0.05, STEP = 1.25, PAGE = 4, LINE = 40, WHEEL = 500, STAY = 2500;
  const [room, picture, message, bar] = ['room', 'picture', 'message', 'bar'].map((id) => document.getElementById(id));
  const buttons = Object.fromEntries(['smaller', 'larger', 'own', 'fit'].map((id) => [id, document.getElementById(id)]));
  const tell = (...words) => window.ipc.postMessage(words.join(' '));

  let size = null; // of the picture that is shown
  let zoom = null; // chosen by the reader; null fits
  let corner = null; // its top left; null: at the top, and in the middle
  let asked = 0;
  let from = null;

  const area = () => ({ width: room.clientWidth, height: room.clientHeight });
  const fitting = () => {
    const { width, height } = area();
    const [across, down] = [width / size.width, height / size.height];
    return Math.min(1, size.height > size.width * PAGE ? across : Math.min(across, down)) || Number.MIN_VALUE;
  };
  const held = (edge, length, space) =>
    length <= space ? (space - length) / 2 : Math.min(0, Math.max(space - length, edge));
  const shown = () => {
    const now = zoom ?? fitting();
    const [width, height] = [size.width * now, size.height * now];
    const { width: across, height: down } = area();
    return {
      zoom: now, width, height,
      left: held(corner ? corner.x : (across - width) / 2, width, across),
      top: held(corner ? corner.y : 0, height, down),
    };
  };

  const place = () => {
    if (!size) return;
    const at = shown();
    const { width, height } = area();
    Object.assign(picture.style, {
      left: `${Math.round(at.left)}px`, top: `${Math.round(at.top)}px`,
      width: `${at.width}px`, height: `${at.height}px`,
    });
    room.classList.toggle('moves', at.width > width + 0.5 || at.height > height + 0.5);
    buttons.fit.classList.toggle('on', zoom === null);
    const percent = at.zoom * 100;
    document.getElementById('zoom').textContent = `${percent < 10 ? percent.toFixed(1) : Math.round(percent)}%`;
    tell('place', zoom ?? 'fit', corner ? corner.x : 'none', corner ? corner.y : 'none', at.zoom);
  };
  const move = (x, y) => {
    if (!size) return;
    const at = shown();
    const { width, height } = area();
    corner = { x: held(at.left + x, at.width, width), y: held(at.top + y, at.height, height) };
    place();
  };
  const zoomTo = (wanted, x, y) => {
    if (!size) return;
    const old = shown();
    zoom = Math.min(MOST, Math.max(Math.min(LEAST, fitting()), wanted));
    const grown = zoom / old.zoom;
    corner = { x: x - (x - old.left) * grown, y: y - (y - old.top) * grown };
    place();
  };
  const aroundMiddle = (wanted) => zoomTo(wanted, area().width / 2, area().height / 2);
  const step = (larger) => {
    if (!size) return;
    const old = shown().zoom;
    const wanted = larger ? old * STEP : old / STEP;
    aroundMiddle((old < 1 && wanted > 1) || (old > 1 && wanted < 1) ? 1 : wanted);
  };
  const own = () => aroundMiddle(1);
  const fit = () => { zoom = corner = null; place(); };

  // The buttons come with the pointer, and go once it rests.
  let going = 0;
  const showBar = () => {
    bar.hidden = !size;
    clearTimeout(going);
    going = setTimeout(() => (bar.matches(':hover') ? showBar() : (bar.hidden = true)), STAY);
  };

  // `next` is the size of the picture as it is now, or null with the reason not to show it.
  // The one shown before stays until there is another.
  const show = (next, reason) => {
    const mine = ++asked;
    const refuse = (told) => {
      message.textContent = told;
      message.hidden = Boolean(size);
      tell('failed');
    };
    if (!next) return refuse(reason);
    const image = new Image();
    image.alt = '';
    image.draggable = false;
    image.onerror = () => mine === asked && refuse(reason);
    image.onload = () => {
      if (mine !== asked) return;
      if (!size || size.width !== next.width || size.height !== next.height) {
        if (size) zoom = corner = null;
        size = next;
      }
      picture.replaceChildren(image);
      picture.hidden = false;
      message.hidden = true;
      place();
      showBar();
      tell('drawn');
    };
    image.src = `/picture?${mine}`;
  };

  const keys = {
    ArrowLeft: () => move(LINE, 0), ArrowRight: () => move(-LINE, 0),
    ArrowUp: () => move(0, LINE), ArrowDown: () => move(0, -LINE),
    PageUp: () => move(0, area().height - LINE), PageDown: () => move(0, LINE - area().height),
    Home: () => move(0, Infinity), End: () => move(0, -Infinity),
  };
  const key = (name, shift) => {
    const does = name === ' ' ? keys[shift ? 'PageUp' : 'PageDown'] : keys[name];
    if (does) does();
    return Boolean(does);
  };

  addEventListener('keydown', (event) => {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (key(event.key, event.shiftKey)) event.preventDefault();
  });
  addEventListener('wheel', (event) => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? LINE : event.deltaMode === 2 ? area().height : 1;
    const [x, y] = [-event.deltaX * unit, -event.deltaY * unit];
    if (event.ctrlKey || event.metaKey) {
      if (size) zoomTo(shown().zoom * Math.exp(y / WHEEL), event.clientX, event.clientY);
    } else if (event.shiftKey && !x) move(y, 0);
    else move(x, y);
  }, { passive: false });
  // Two fingers on the trackpad of a Mac.
  let pinched = 1;
  addEventListener('gesturestart', (event) => { event.preventDefault(); pinched = size ? shown().zoom : 1; });
  addEventListener('gesturechange', (event) => {
    event.preventDefault();
    zoomTo(pinched * event.scale, event.clientX, event.clientY);
  });
  room.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return;
    room.setPointerCapture(event.pointerId);
    room.classList.add('held');
    from = event;
  });
  addEventListener('pointermove', (event) => {
    showBar();
    if (!from) return;
    move(event.clientX - from.clientX, event.clientY - from.clientY);
    from = event;
  });
  for (const end of ['pointerup', 'pointercancel']) {
    room.addEventListener(end, () => { from = null; room.classList.remove('held'); });
  }
  for (const [id, does] of [['smaller', () => step(false)], ['larger', () => step(true)], ['own', own], ['fit', fit]]) {
    buttons[id].addEventListener('click', does);
  }
  addEventListener('resize', place);
  addEventListener('contextmenu', (event) => event.preventDefault());

  const start = ({ next, reason, tips, at }) => {
    for (const [id, tip] of Object.entries(tips)) buttons[id].title = tip;
    if (at) ({ zoom, corner } = at);
    show(next, reason);
  };
  return { start, show, step, own, fit, key };
})();
