(() => {
  const frames = document.querySelectorAll('#demo [data-frame]');
  const button = document.querySelector('#play');
  const label = button.querySelector('span');
  const seek = document.querySelector('#seek');
  const clock = document.querySelector('#clock');
  const progress = document.querySelector('#progress');
  const duration = Number(seek.max);
  let timer;
  let start;

  function render(time) {
    if (time >= duration) {
      clearInterval(timer);
      timer = null;
      time = duration;
    }
    seek.value = time;
    progress.style.width = `${100 * time / duration}%`;
    frames.forEach((frame, index) => {
      frame.style.visibility = time >= index * duration / frames.length ? 'visible' : 'hidden';
    });
    const text = `0:${String(Math.floor(time)).padStart(2, '0')} / 0:${duration}`;
    if (clock.value !== text) clock.value = text;
    const action = timer ? 'Pause' : time === duration ? 'Replay' : 'Play';
    if (label.textContent !== action) label.textContent = action;
    button.dataset.state = action.toLowerCase();
  }

  button.addEventListener('click', () => {
    if (timer) {
      clearInterval(timer);
      timer = null;
      render(seek.valueAsNumber);
      return;
    }
    const time = seek.valueAsNumber === duration ? 0 : seek.valueAsNumber;
    start = performance.now() - time * 1000;
    timer = setInterval(() => render((performance.now() - start) / 1000), 100);
    render(time);
  });

  seek.addEventListener('input', () => {
    start = performance.now() - seek.valueAsNumber * 1000;
    render(seek.valueAsNumber);
  });

  render(duration);
})();
