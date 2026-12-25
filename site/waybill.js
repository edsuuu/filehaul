// Copia o comando do canhoto e repete a sessão gravada na guia. Sem JavaScript, a página já mostra o estado final.
class Waybill {
  static speed = 3;
  static holdSeconds = { command: 1.5, interrupted: 6 };
  static labels = { sending: 'Enviando', interrupted: 'Interrompido', resumed: 'Retomando', verified: 'Conferido' };

  constructor(root, transcript) {
    this.root = root;
    this.stamp = root.querySelector('.stamp');
    this.scale = root.querySelector('.scale');
    this.load = root.querySelector('[data-load]');
    this.output = root.querySelector('[data-output]');
    this.button = root.querySelector('[data-play]');
    this.trips = [...root.querySelectorAll('.trip')].map((element) => ({
      element,
      label: element.querySelector('[data-weight]'),
      weight: Number(element.querySelector('[data-weight]').textContent),
    }));
    this.total = this.trips[0].weight + this.trips[1].weight;
    this.frames = this.readFrames(transcript, this.output.textContent);
    this.clock = 0;
    this.index = this.frames.length - 1;
    this.isPlaying = false;
  }

  readFrames(transcript, finalOutput) {
    const frames = [];
    let start = 0;
    let delivered = 0;

    for (const line of transcript.querySelectorAll('[data-state]')) {
      const { state } = line.dataset;

      if (state === 'verified') {
        break;
      }

      const recorded = JSON.parse(line.dataset.frames ?? '[]');

      if (!recorded.length) {
        frames.push({ at: start, state, delivered, output: '' });
        start += Waybill.holdSeconds.command;
        continue;
      }

      for (const [seconds, output] of recorded) {
        delivered = Math.max(delivered, Number(output.match(/([\d.]+) MiB de/)?.[1] ?? 0));
        frames.push({ at: start + seconds, state, delivered, output });
      }

      start += recorded.at(-1)[0];

      if (line.textContent.endsWith('^C')) {
        frames.push({ at: start, state: 'interrupted', delivered, output: line.textContent });
        start += Waybill.holdSeconds.interrupted;
      }
    }

    return [...frames, { at: start, state: 'verified', delivered: this.total, output: finalOutput }];
  }

  render(index) {
    const { state, delivered, output } = this.frames[index];
    const [first, second] = this.trips;
    this.index = index;
    this.carry(first, Math.min(delivered, first.weight), state === 'sending' ? 'running' : 'interrupted');
    this.carry(second, Math.max(0, delivered - first.weight), { resumed: 'resumed', verified: 'verified' }[state] ?? 'waiting');
    this.scale.style.setProperty('--load', delivered / this.total);
    this.load.textContent = Math.round(delivered);
    this.output.textContent = output.trim().replace(/ {3,}/g, '  ');

    if (this.root.dataset.state === state) {
      return;
    }

    this.root.dataset.state = state;
    this.stamp.textContent = Waybill.labels[state];
  }

  carry(trip, weight, state) {
    trip.element.dataset.state = state;
    trip.element.style.setProperty('--done', weight / trip.weight);
    trip.label.textContent = Math.round(weight);
  }

  play() {
    if (this.index === this.frames.length - 1) {
      this.clock = 0;
      this.render(0);
    }

    this.isPlaying = true;
    this.button.textContent = 'Pausar';
    this.last = performance.now();
    requestAnimationFrame((now) => this.advance(now));
  }

  pause() {
    this.isPlaying = false;
    this.button.textContent = this.index === this.frames.length - 1 ? 'Repetir' : 'Continuar';
  }

  finish() {
    this.render(this.frames.length - 1);
    this.pause();
  }

  advance(now) {
    if (!this.isPlaying) {
      return;
    }

    // O quadro pode ter começado antes do clique, e a aba escondida acumula tempo parado.
    this.clock += (Math.min(Math.max(now - this.last, 0), 100) / 1000) * Waybill.speed;
    this.last = now;
    const index = this.frames.findLastIndex(({ at }) => at <= this.clock);

    if (index !== this.index) {
      this.render(index);
    }

    if (index === this.frames.length - 1) {
      this.pause();
      return;
    }

    requestAnimationFrame((next) => this.advance(next));
  }

  start(motion) {
    if (motion.matches) {
      return;
    }

    this.button.hidden = false;
    this.root.querySelector('[data-speed]').hidden = false;
    // A última saída é a mais comprida: o lugar dela fica guardado e a página não anda durante a cena.
    this.output.style.minHeight = `${this.output.offsetHeight}px`;
    this.button.addEventListener('click', () => (this.isPlaying ? this.pause() : this.play()));
    // Quem mexe na guia para a cena; o próprio botão já faz isso.
    for (const type of ['pointerdown', 'keydown']) {
      this.root.addEventListener(type, ({ target }) => this.isPlaying && !target.closest('[data-play]') && this.pause());
    }
    motion.addEventListener('change', () => this.finish());
    this.play();
  }
}

class CopyButton {
  constructor(button) {
    this.button = button;
    this.name = button.textContent;
    button.hidden = false;
    button.setAttribute('aria-live', 'polite');
    button.addEventListener('click', () => this.copy());
  }

  async copy() {
    let answer = 'Copiado';

    try {
      await navigator.clipboard.writeText(this.button.dataset.copy);
    } catch {
      getSelection().selectAllChildren(this.button.parentElement.querySelector('code'));
      answer = 'Copie à mão';
    }

    this.button.textContent = answer;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => (this.button.textContent = this.name), 2500);
  }
}

// Cada barra enche no tempo que foi medido, em escala.
class MeasuredTimes {
  constructor(list) {
    list.classList.add('empty');
    new IntersectionObserver((entries, observer) => {
      if (!entries.some(({ isIntersecting }) => isIntersecting)) {
        return;
      }

      list.classList.remove('empty');
      observer.disconnect();
    }, { threshold: 0.4 }).observe(list);
  }
}

document.querySelectorAll('[data-copy]').forEach((button) => new CopyButton(button));

const motion = matchMedia('(prefers-reduced-motion: reduce)');
const transcript = document.querySelector('[data-transcript]');

if (transcript) {
  new Waybill(document.querySelector('.waybill'), transcript).start(motion);
}

if (transcript && !motion.matches) {
  new MeasuredTimes(document.querySelector('.times'));
}
