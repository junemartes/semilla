// The gestures. One finger moves the canvas, or the inside of the card. Two fingers zoom.
'use strict';

(graph => {
  const { byId } = graph.dom;
  const { camera, isCalm, moveBy, zoomAt } = graph.camera;
  const view = byId('view');
  const TAP = 7;          // a shorter way is a tap
  const SLOWDOWN = 320;   // the time constant of the roll after a drag, in milliseconds
  const fingers = new Map();
  let isDrag = false;     // the last gesture was not a tap
  let pinch = 0;          // the distance of two fingers
  let grip = null;        // the place and the speed of the first finger
  let roll = 0;

  const canScroll = (element, direction) => direction > 0
    ? element.scrollTop + element.clientHeight < element.scrollHeight - 1 : element.scrollTop > 0;

  // The part of the card that a finger or the wheel scrolls.
  function scrollerAt(target) {
    const signature = target.closest('.signature');
    const isLong = signature && signature.scrollHeight > signature.clientHeight + 1;
    return isLong ? signature : target.closest('.body');
  }

  // Move the canvas or the text. The result is false at the end of the text.
  function shift(dx, dy) {
    const body = grip?.isInside && grip.body;
    if (!body) {
      moveBy(dx, dy);
      return true;
    }
    const before = body.scrollTop;
    body.scrollTop = before - dy / camera.scale;
    graph.scroll.update();
    return body.scrollTop !== before;
  }

  view.addEventListener('pointerdown', event => {
    const { pointerId, clientX: x, clientY: y, timeStamp: time } = event;
    fingers.set(pointerId, { x, y });
    isDrag = fingers.size > 1;
    pinch = 0;
    cancelAnimationFrame(roll);
    byId('world').classList.remove('glide');
    grip = { body: scrollerAt(event.target), isInside: false, x, y, speedX: 0, speedY: 0, time };
  });

  // The first move decides: a vertical move in a text that can scroll goes to the text.
  function startDrag(x, y) {
    const [wayX, wayY] = [x - grip.x, y - grip.y];
    if (Math.abs(wayX) + Math.abs(wayY) < TAP) return false;
    const isVertical = Math.abs(wayY) > Math.abs(wayX);
    grip.isInside = Boolean(grip.body && isVertical && canScroll(grip.body, wayY < 0 ? 1 : -1));
    isDrag = true;
    return true;
  }

  function drag(dx, dy, time) {
    const passed = Math.max(1, time - grip.time);
    grip.speedX = 0.6 * dx / passed + 0.4 * grip.speedX;
    grip.speedY = 0.6 * dy / passed + 0.4 * grip.speedY;
    grip.time = time;
    shift(dx, dy);
  }

  function zoom() {
    const [a, b] = [...fingers.values()];
    const distance = Math.hypot(a.x - b.x, a.y - b.y);
    if (pinch) zoomAt((a.x + b.x) / 2, (a.y + b.y) / 2, distance / pinch);
    pinch = distance;
    isDrag = true;
    Object.assign(grip, { speedX: 0, speedY: 0, isInside: false });
  }

  view.addEventListener('pointermove', event => {
    const finger = fingers.get(event.pointerId);
    if (!finger) return;
    const { clientX: x, clientY: y } = event;
    if (fingers.size === 1) {
      if (!isDrag && !startDrag(x, y)) return;
      drag(x - finger.x, y - finger.y, event.timeStamp);
    }
    Object.assign(finger, { x, y });
    if (fingers.size === 2) zoom();
  });

  // The canvas rolls on after a fast drag, and it becomes slower.
  function startRoll() {
    let { speedX, speedY } = grip;
    let last = performance.now();
    const next = now => {
      const passed = Math.min(40, now - last);
      const slower = Math.exp(-passed / SLOWDOWN);
      last = now;
      speedX *= slower;
      speedY *= slower;
      const isMoving = Math.hypot(speedX, speedY) > 0.02 && shift(speedX * passed, speedY * passed);
      if (isMoving) roll = requestAnimationFrame(next);
    };
    roll = requestAnimationFrame(next);
  }

  function lift(event) {
    if (!fingers.delete(event.pointerId)) return;
    pinch = 0;
    const isFast = grip && event.timeStamp - grip.time <= 60;
    if (!fingers.size && isDrag && isFast && !isCalm()) startRoll();
  }
  addEventListener('pointerup', lift);
  addEventListener('pointercancel', lift);

  view.addEventListener('wheel', event => {
    event.preventDefault();
    const body = scrollerAt(event.target);
    if (event.ctrlKey || event.metaKey) zoomAt(event.clientX, event.clientY, Math.exp(-event.deltaY * 0.01));
    else if (body && canScroll(body, event.deltaY)) {
      body.scrollTop += event.deltaY / camera.scale;
      graph.scroll.update();
    } else {
      if (grip) grip.isInside = false;
      shift(-event.deltaX, -event.deltaY);
    }
  }, { passive: false });
  // Safari has its own zoom of the page.
  document.addEventListener('gesturestart', event => event.preventDefault());

  // True one time after a drag: the click at its end is not a tap.
  function takeDrag() {
    const wasDrag = isDrag;
    isDrag = false;
    return wasDrag;
  }

  graph.gestures = { takeDrag };
})(SemillaGraph);
