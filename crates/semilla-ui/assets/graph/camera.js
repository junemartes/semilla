// The camera over the world. The world has the map and, over it, the open card with its neighbours.
'use strict';

(graph => {
  const { byId } = graph.dom;
  const [world, map, focus, dock] = ['world', 'map', 'focus', 'dock'].map(byId);
  const WIDTH = 374;     // the width of a card and of a column of the map
  const FULL_WIDTH = 820;
  const TOP = 59;        // the height of the upper bar
  const MARGIN = 14;     // the free space at the sides of the screen
  const isCalm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

  const camera = { x: 0, y: 0, scale: 1 };

  // The scale that lets a card use the full width of a phone.
  const fitScale = () => Math.min(1.1, (innerWidth - MARGIN) / WIDTH);
  const scaleFor = width => Math.min(fitScale(), (innerWidth - MARGIN) / width);

  function apply(isGliding = false) {
    graph.bubble.hide();
    world.classList.toggle('glide', isGliding && !isCalm());
    world.classList.toggle('far', camera.scale < 0.45);
    world.classList.toggle('middle', camera.scale < 0.75);
    world.style.transform = `translate(${camera.x}px,${camera.y}px) scale(${camera.scale})`;
  }

  function moveTo(position, isGliding = true) {
    Object.assign(camera, position);
    apply(isGliding);
  }

  function moveBy(dx, dy) {
    moveTo({ x: camera.x + dx, y: camera.y + dy }, false);
  }

  // The width of the layer of the card.
  const cardWidth = () => graph.state.isFull ? Math.max(WIDTH, Math.min(FULL_WIDTH, innerWidth - MARGIN)) : WIDTH;

  // Put the open card at the top of the screen, with the lower part of its callers above it.
  function aimAtCard(card) {
    const { isFull } = graph.state;
    const scale = isFull ? scaleFor(focus.offsetWidth) : fitScale();
    const above = focus.querySelector('.up') ? 66 : 12;
    const top = isFull ? 6 : TOP + above * scale;
    moveTo({
      scale,
      x: (innerWidth - focus.offsetWidth * scale) / 2 - focus.offsetLeft * scale,
      y: top - (focus.offsetTop + card.offsetTop) * scale,
    });
  }

  function showMap() {
    const scale = scaleFor(map.offsetWidth);
    moveTo({ scale, x: (innerWidth - map.offsetWidth * scale) / 2, y: TOP + 16 });
  }

  // The position of an element in the world, before the scale.
  function placeOf(element) {
    const [box, base] = [element.getBoundingClientRect(), map.getBoundingClientRect()];
    const scale = base.width / map.offsetWidth;
    return { x: (box.left - base.left) / scale, y: (box.top - base.top) / scale };
  }

  // The map at the item of the card that closes.
  function showItem(element) {
    const { x, y } = placeOf(element);
    const scale = fitScale();
    const isWide = map.offsetWidth > WIDTH;
    moveTo({
      scale,
      x: isWide ? innerWidth / 2 - (x + 90) * scale : (innerWidth - map.offsetWidth * scale) / 2,
      y: Math.min(TOP + 16, innerHeight * 0.4 - y * scale),
    });
  }

  function showGroup(element) {
    const { x, y } = placeOf(element);
    moveTo({ x: innerWidth / 2 - (x + WIDTH / 2) * camera.scale, y: TOP + 16 - y * camera.scale });
  }

  // Back to the part of the map from before the card.
  let before = { ...camera };

  function leaveMap() {
    before = { ...camera };
  }

  function comeBack() {
    moveTo(before);
  }

  // Bring an element that got the focus of the keyboard into the space between the bars.
  function showFocus(element) {
    const top = camera.y + placeOf(element).y * camera.scale;
    const left = camera.x + placeOf(element).x * camera.scale;
    const { width, height } = element.getBoundingClientRect();
    const low = innerHeight - dock.offsetHeight - MARGIN;
    const dy = top < TOP + MARGIN ? TOP + MARGIN - top : Math.min(0, Math.max(low - top - height, TOP + MARGIN - top));
    const dx = left < 0 ? MARGIN - left : Math.min(0, Math.max(innerWidth - MARGIN - left - width, MARGIN - left));
    if (dx || dy) moveTo({ x: camera.x + dx, y: camera.y + dy });
  }

  // The place of a new card: at its item on the map, or in the middle of the screen.
  function placeForCard(element) {
    if (element) return placeOf(element);
    return {
      x: (innerWidth / 2 - camera.x) / camera.scale - WIDTH / 2,
      y: (innerHeight * 0.3 - camera.y) / camera.scale,
    };
  }

  function zoomAt(x, y, factor) {
    const scale = Math.min(6, Math.max(0.12, camera.scale * factor));
    const ratio = scale / camera.scale;
    moveTo({ scale, x: x - (x - camera.x) * ratio, y: y - (y - camera.y) * ratio }, false);
  }

  // The heights that the bars leave for the text of the card.
  function heightsFor(headHeight, sides) {
    const scale = fitScale();
    const inner = innerHeight / scale;
    if (graph.state.isFull) {
      return { full: Math.max(200, (innerHeight - dock.offsetHeight - 10) / scale - headHeight - 52) };
    }
    const below = graph.state.showStep ? 0 : sides.below * 66;
    const free = inner - TOP - dock.offsetHeight - headHeight - 50 - sides.above * 66 - below - 12;
    return { most: Math.max(170, Math.min(760, free)) };
  }

  graph.camera = {
    camera, isCalm, moveBy, cardWidth, aimAtCard, showMap, showItem, showGroup, leaveMap, comeBack, showFocus,
    placeForCard, zoomAt, heightsFor,
  };
})(SemillaGraph);
