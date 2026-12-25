// A página de site/ e o design system em seis larguras, nos dois temas, com e sem movimento, e nos tamanhos entre elas.
// PRINTS=<pasta> grava os prints, só no Chromium. TEXT_FONT=<família> troca a fonte do sistema, para imitar uma máquina com letra mais larga.
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

const sizes = [[320, 568], [375, 812], [768, 1024], [1024, 768], [1440, 900], [1920, 1080]];
// Entre um desenho e outro: celular deitado, janela dividida e os dois lados de cada limite do CSS.
const betweenSizes = [[600, 900], [667, 375], [767, 1024], [844, 390], [932, 430], [1099, 800], [1100, 800], [1280, 720]];
const siteUrl = 'http://filehaul.test/site/index.html';
const pages = [
    { name: 'page', url: siteUrl, links: 6 },
    { name: 'design-system', url: 'http://filehaul.test/docs/design-system.html', links: 0 },
];
const textFont = process.env.TEXT_FONT;

let problems: string[];

// Razão de contraste da WCAG entre duas cores calculadas. O beforeEach também a põe em window, para inspect usar.
function contrast(first: string, second: string) {
    const [high, low] = [first, second].map((color) => {
        const [red, green, blue] = color.match(/[\d.]+/g)!.slice(0, 3).map((value) => Number(value) / 255).map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));

        return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    }).sort((one, other) => other - one);

    return (high + 0.05) / (low + 0.05);
}

test.beforeEach(async ({ page, context }) => {
    problems = [];
    page.on('pageerror', (error) => problems.push(`erro na página: ${error.message}`));
    page.on('console', (message) => message.type() === 'error' && problems.push(`erro no console: ${message.text()}`));
    page.on('response', (response) => response.status() >= 400 && problems.push(`${response.status()} em ${response.url()}`));

    await context.addInitScript(`window.contrast = ${contrast}`);

    // Os arquivos saem direto do disco: sem servidor, sem porta e sem rede.
    await context.route(/^https?:/, (route) => {
        const { hostname, pathname } = new URL(route.request().url());

        return hostname === 'filehaul.test' ? route.fulfill({ path: join(import.meta.dirname, '..', pathname) }) : route.abort();
    });
});

test.afterEach(() => expect(problems).toEqual([]));

// Roda dentro da página e devolve o que está errado nela.
async function inspect(isReduced: boolean) {
    const found = new Set<string>();
    const root = document.documentElement;
    const describe = (node: Element) => `${node.tagName.toLowerCase()} "${(node.getAttribute('aria-label') ?? node.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 40)}"`;
    const paint = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));

    const ancestors = (node: Element) => {
        const list: Element[] = [];

        for (let each: Element | null = node; each && each !== root; each = each.parentElement) {
            list.push(each);
        }

        return list;
    };

    await paint();
    const animations = document.getAnimations();

    if (isReduced && animations.length) {
        found.add(`movimento com prefers-reduced-motion: ${animations.length} animações`);
    }

    animations.forEach((animation) => animation.finish());

    for (const image of document.images) {
        image.loading = 'eager';
        await image.decode().catch(() => {});

        if (!image.naturalWidth) {
            found.add(`imagem quebrada: ${image.currentSrc}`);
        }
    }

    await document.fonts.ready;

    if (![...document.fonts].some((face) => face.family.includes('Big Shoulders') && face.status === 'loaded')) {
        found.add('fonte não carregou: Big Shoulders');
    }

    scrollTo({ top: 0, behavior: 'instant' });
    await paint();

    if (root.scrollWidth > root.clientWidth) {
        found.add(`rolagem lateral: ${root.scrollWidth} em ${root.clientWidth} px`);
    }

    // Fica fora da tela de propósito: o atalho, até ter foco. E no celular o índice mostra só o número; o nome vai para o leitor de tela.
    const isShown = (node: Element) => {
        const offscreen = node.closest('.skip');

        return node.checkVisibility({ visibilityProperty: true }) && !(node.matches('.index span') && node.clientWidth <= 1) && !(offscreen && offscreen.getBoundingClientRect().bottom < 0);
    };

    type Box = { owner: Element, left: number, top: number, right: number, bottom: number };
    // Com foco, o atalho cobre o topo até a pessoa sair dele. É o papel dele, então só ele pode ficar por cima.
    const isSkipLink = (node: Element) => node.matches('.skip');
    const lines: (Box & { text: Node })[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);

    while (walker.nextNode()) {
        const text = walker.currentNode as Text;
        const owner = text.parentElement!;

        if (!text.data.trim() || !isShown(owner)) {
            continue;
        }

        const holder = ancestors(owner).find((each) => getComputedStyle(each).display !== 'inline')!;
        const edge = holder.getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(text);
        const rects = [...range.getClientRects()].filter(({ width, height }) => width >= 1 && height >= 1);

        // Comando, endereço e cabeçalho podem quebrar em qualquer letra; palavra comum, não.
        for (const { 0: word, index } of rects.length > 1 ? text.data.matchAll(/(?<!\S)[\p{L}\p{N}]{2,20}(?!\S)/gu) : []) {
            range.setStart(text, index);
            range.setEnd(text, index + word.length);

            if (new Set([...range.getClientRects()].filter(({ width }) => width >= 1).map(({ top }) => Math.round(top))).size > 1) {
                found.add(`palavra partida: ${word}`);
            }
        }

        for (const { left, top, right, bottom } of rects) {
            if (left < -1 || right > innerWidth + 1) {
                found.add(`texto fora da tela: ${describe(owner)}`);
            }

            if (left < edge.left - 1 || right > edge.right + 1) {
                found.add(`texto vaza da caixa: ${describe(owner)}`);
            }

            const isCut = ancestors(owner).some((each) => {
                const box = each.getBoundingClientRect();
                const { overflowX, overflowY } = getComputedStyle(each);

                return (overflowX !== 'visible' && (left < box.left - 1 || right > box.right + 1)) || (overflowY !== 'visible' && (top < box.top - 1 || bottom > box.bottom + 1));
            });

            if (isCut) {
                found.add(`texto cortado: ${describe(owner)}`);
            }

            lines.push({ text, owner, left, top, right, bottom });
        }
    }

    // O retângulo da linha inclui a folga da fonte, tirada aqui: só conta letra em cima de letra.
    const inked = lines.filter(({ owner }) => !isSkipLink(owner)).map((line) => {
        const slack = (line.bottom - line.top) / 4;

        return { ...line, top: line.top + slack, bottom: line.bottom - slack };
    }).sort((first, second) => first.top - second.top);

    inked.forEach((line, position) => {
        for (const other of inked.slice(position + 1)) {
            if (other.top >= line.bottom) {
                break;
            }

            if (other.text !== line.text && other.left < line.right - 1 && line.left < other.right - 1) {
                found.add(`texto sobreposto: ${describe(line.owner)} e ${describe(other.owner)}`);
            }
        }
    });

    const controls: Box[] = [];

    for (const control of document.querySelectorAll('a[href], button, video')) {
        if (!isShown(control)) {
            continue;
        }

        const box = control.getBoundingClientRect();
        // Link no meio de uma frase tem a altura da linha: é a exceção "inline" da WCAG 2.5.8.
        const isInSentence = getComputedStyle(control).display === 'inline' && control.parentElement!.textContent!.trim() !== control.textContent!.trim();

        const minimum = innerWidth <= 767 && !isSkipLink(control) ? 44 : 24;

        if (!isInSentence && (box.width < 23.99 || box.height < minimum - 0.01)) {
            found.add(`alvo menor que ${minimum} px: ${describe(control)} ${Math.round(box.width)}x${Math.round(box.height)}`);
        }

        if (box.left < -1 || box.right > innerWidth + 1) {
            found.add(`controle fora da tela: ${describe(control)}`);
        }

        const [{ left, top, right, bottom }] = control.getClientRects();
        controls.push({ owner: control, left, top, right, bottom });
    }

    // Desce a página inteira e confere o que está por cima do meio de cada linha e de cada controle.
    let pending: Box[] = [...lines, ...controls];

    for (let offset = 0; pending.length; offset += innerHeight * 0.8) {
        scrollTo({ top: offset, behavior: 'instant' });
        pending = pending.filter(({ owner, left, top, right, bottom }) => {
            const y = (top + bottom) / 2 - scrollY;

            if (y <= 1 || y >= innerHeight - 1) {
                return true;
            }

            const above = document.elementFromPoint((left + right) / 2, y);

            if (!above || !(owner.contains(above) || isSkipLink(above))) {
                found.add(`coberto: ${describe(owner)} por ${above ? `${describe(above)} .${above.className}` : 'nada'}`);
            }

            return false;
        });

        if (scrollY + 1 < offset) {
            break;
        }
    }

    pending.forEach(({ owner }) => found.add(`inalcançável com a rolagem: ${describe(owner)}`));
    scrollTo({ top: 0, behavior: 'instant' });

    // Contraste AA com as cores calculadas. A página só usa cor sólida, então basta o primeiro fundo pintado.
    for (const owner of new Set(lines.map((line) => line.owner))) {
        if (owner.closest(':disabled')) {
            continue;
        }

        const { color, fontSize, fontWeight } = getComputedStyle(owner);
        const pixels = parseFloat(fontSize);
        const minimum = pixels >= 24 || (pixels >= 18.66 && Number(fontWeight) >= 700) ? 3 : 4.5;
        const paper = ancestors(owner).map((each) => getComputedStyle(each).backgroundColor).find((each) => each !== 'rgba(0, 0, 0, 0)')!;
        const ratio = contrast(color, paper);

        if (ratio < minimum) {
            found.add(`contraste ${ratio.toFixed(2)}, mínimo ${minimum}: ${describe(owner)}`);
        }
    }

    // Traço, seta, X e agulha carregam informação: 3:1 contra a folha, na cor deles ou na do contorno.
    for (const mark of document.querySelectorAll('.run, .run i, .strip, .index, .arc, .needle')) {
        const { backgroundColor, borderTopColor, borderTopWidth, fill, stroke } = getComputedStyle(mark);
        const paper = ancestors(mark.parentElement!).map((each) => getComputedStyle(each).backgroundColor).find((each) => each !== 'rgba(0, 0, 0, 0)')!;
        const ink = [mark.matches('.arc') && stroke, mark.matches('.needle') && fill, parseFloat(borderTopWidth) >= 2 && borderTopColor, backgroundColor].find(Boolean) as string;

        // A marca de conferido encosta no traço da mesma cor: quem a separa é o desenho claro dentro dela.
        if (contrast(ink, paper) < 3 && !mark.matches('.run i')) {
            found.add(`traço com menos de 3:1: ${mark.parentElement!.className}`);
        }
    }

    return [...found];
}

async function open(page: Page, url: string, [width, height]: number[], colorScheme: 'dark' | 'light', reducedMotion: 'no-preference' | 'reduce') {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ colorScheme, reducedMotion });
    await page.goto(url);
    textFont && await page.addStyleTag({ content: `:root { --font-text: "${textFont}"; }` });
}

async function print(page: Page, browserName: string, name: string) {
    if (process.env.PRINTS && browserName === 'chromium') {
        await page.screenshot({ path: join(process.env.PRINTS, `${name}.png`), fullPage: true });
    }
}

for (const { name, url, links } of pages) {
    for (const size of sizes) {
        for (const theme of ['light', 'dark'] as const) {
            for (const reducedMotion of ['reduce', 'no-preference'] as const) {
                test(`${name}, ${size[0]} px, ${theme}, movimento ${reducedMotion}`, async ({ page, browserName }) => {
                    await open(page, url, size, theme, reducedMotion);
                    await expect(page.locator('.top a:not(.brand)').filter({ visible: true })).toHaveCount(links);
                    const found = await page.evaluate(inspect, reducedMotion === 'reduce');
                    reducedMotion === 'reduce' && await print(page, browserName, `${name}-${theme}-${size[0]}`);
                    expect(found).toEqual([]);
                });
            }
        }
    }

    for (const size of betweenSizes) {
        test(`${name}, entre um desenho e outro, em ${size.join('x')}`, async ({ page }) => {
            await open(page, url, size, 'light', 'reduce');
            expect(await page.evaluate(inspect, true)).toEqual([]);
        });
    }
}

for (const size of [...sizes, [600, 900], [1100, 800]]) {
    test(`letra mais larga em ${size[0]} px: nada cortado nem sobreposto`, async ({ page }) => {
        await open(page, siteUrl, size, 'light', 'reduce');
        await page.addStyleTag({ content: 'body, body * { letter-spacing: 0.06em }' });
        expect(await page.evaluate(inspect, true)).toEqual([]);
    });

    test(`cada estado da guia em ${size[0]} px: nada fora do lugar e a guia não muda de altura`, async ({ page }) => {
        await page.clock.install();
        await open(page, siteUrl, size, 'light', 'no-preference');
        const stamp = page.locator('.stamp');
        const height = () => page.locator('.waybill').evaluate((node) => node.offsetHeight);
        const heights = new Set<number>();
        const play = page.locator('[data-play]');

        for (const state of ['Enviando', 'Interrompido', 'Retomando', 'Conferido']) {
            for (let step = 0; step < 40 && await stamp.textContent() !== state; step++) {
                await page.clock.runFor(500);
            }

            await expect(stamp).toHaveText(state);
            state !== 'Conferido' && await play.click();
            expect(await page.evaluate(inspect, false), state).toEqual([]);
            heights.add(await height());
            state !== 'Conferido' && await play.click();
        }

        expect([...heights], 'altura da guia em cada estado').toHaveLength(1);
    });
}

test('no computador, a guia inteira cabe na primeira dobra, com o título dentro', async ({ page }) => {
    await open(page, siteUrl, [1440, 900], 'light', 'reduce');
    const waybill = page.locator('.waybill');
    await expect(waybill.locator('h1')).toHaveCount(1);
    const { bottom, width, title } = await waybill.evaluate((node) => ({ bottom: node.getBoundingClientRect().bottom, width: node.offsetWidth, title: getComputedStyle(node.querySelector('h1')!).fontSize }));
    expect(bottom).toBeLessThanOrEqual(900);
    expect(width).toBeGreaterThan(1440 * 0.8);
    expect(title).toBe('56px');
});

test('a segunda viagem começa onde a primeira caiu, e as duas somam o peso total', async ({ page }) => {
    for (const size of sizes) {
        await open(page, siteUrl, size, 'light', 'reduce');
        const trips = await page.locator('.trip').evaluateAll((nodes) => nodes.map((node) => {
            const { left, right, width } = node.querySelector('.run')!.getBoundingClientRect();

            return { left, right, width, weight: Number(node.querySelector('[data-weight]')!.textContent) };
        }));
        const [first, second] = trips;
        expect(first.weight + second.weight).toBe(1024);
        expect(Math.abs(first.right - second.left)).toBeLessThan(1.5);
        expect(first.width / (first.width + second.width)).toBeCloseTo(first.weight / 1024, 2);
    }
});

test('o número do índice é o do campo da guia e o da seção', async ({ page }) => {
    await open(page, siteUrl, [375, 812], 'light', 'reduce');
    const fields = await page.locator('.waybill .number').allTextContents();
    expect(fields).toEqual(['1', '2', '3', '4', '5']);
    await expect(page.getByRole('link', { name: '1 Uso' })).toBeVisible();

    for (const [index, link] of (await page.locator('.index a').all()).entries()) {
        expect(await link.locator('b').textContent()).toBe(fields[index]);
        const section = page.locator((await link.getAttribute('href'))!);
        await expect(section.locator('h2 .number')).toHaveText(fields[index]);
    }
});

test('a sessão roda uma vez, pausa, continua, para com a pessoa e repete', async ({ page }) => {
    await page.clock.install();
    await open(page, siteUrl, [1440, 900], 'light', 'no-preference');
    const button = page.locator('[data-play]');
    const load = page.locator('[data-load]');
    const stamp = page.locator('.stamp');
    await expect(button).toHaveText('Pausar');
    await page.clock.runFor(2000);
    await button.click();
    await expect(button).toHaveText('Continuar');
    const paused = await load.textContent();
    expect(Number(paused)).toBeGreaterThan(0);
    expect(Number(paused)).toBeLessThan(520);
    await page.clock.runFor(2000);
    await expect(load).toHaveText(paused!);

    await button.click();
    await page.clock.runFor(500);
    await page.locator('h1').click();
    await expect(button).toHaveText('Continuar');

    await button.click();
    await page.clock.runFor(20000);
    await expect(stamp).toHaveText('Conferido');
    await expect(load).toHaveText('1024');
    await expect(page.locator('[data-weight]')).toHaveText(['520', '504']);
    await expect(page.locator('[data-output]')).toContainText('concluido nome=video.mkv');
    await expect(button).toHaveText('Repetir');
    // Pelo teclado: o Safari não dá foco ao botão no clique.
    await button.press('Enter');
    await expect(stamp).toHaveText('Enviando');
    await expect(button).toBeFocused();
});

test('com movimento reduzido a guia aparece conferida e sem o botão da sessão', async ({ page }) => {
    await open(page, siteUrl, [1440, 900], 'light', 'reduce');
    await expect(page.locator('.stamp')).toHaveText('Conferido');
    await expect(page.locator('[data-play]')).toBeHidden();
    expect(await page.evaluate(() => scrollY)).toBe(0);
});

for (const [isAllowed, label] of [[true, 'Copiado'], [false, 'Copie à mão']] as const) {
    test(`copiar o comando responde ${label}`, async ({ page }) => {
        await page.addInitScript((allowed) => {
            const clipboard = { writeText: async (text: string) => { if (!allowed) { throw new Error('negado'); } document.documentElement.dataset.copied = text; } };
            Object.defineProperty(navigator, 'clipboard', { value: clipboard, configurable: true });
        }, isAllowed);
        await open(page, siteUrl, [320, 568], 'light', 'reduce');
        const button = page.locator('[data-copy]');
        await button.click();
        await expect(button).toHaveText(label);
        expect(await page.evaluate(inspect, true)).toEqual([]);
        const text = await page.evaluate((allowed) => (allowed ? document.documentElement.dataset.copied! : getSelection()!.toString()), isAllowed);
        expect(text.trim()).toBe('filehaul enviar - video.mkv < bilhete.txt');
        await expect(button).toHaveText('Copiar');
    });
}

test('sob o mouse, todo botão continua legível', async ({ page }) => {
    for (const { url } of pages) {
        await open(page, url, [1440, 900], 'light', 'reduce');

        for (const button of await page.locator('button:enabled').filter({ visible: true }).all()) {
            await button.hover();
            const { color, backgroundColor } = await button.evaluate((node) => {
                const style = getComputedStyle(node);

                return { color: style.color, backgroundColor: style.backgroundColor };
            });
            const pair = [color, backgroundColor].join(' / ');
            // Tinta no papel, marinho no amarelo ou o contrário: os pares que tools/conferir_site.py mede.
            expect(['rgb(11, 31, 58) / rgb(245, 247, 250)', 'rgb(11, 31, 58) / rgb(255, 204, 0)', 'rgb(245, 247, 250) / rgb(11, 31, 58)']).toContain(pair);
        }
    }
});

test('os arquivos da página existem e o vídeo só toca se a pessoa mandar', async ({ page }) => {
    await open(page, siteUrl, [375, 812], 'dark', 'reduce');
    const missing = await page.evaluate(async () => {
        const local = [...document.querySelectorAll('[href], [src], [poster]')].flatMap((node) => ['href', 'src', 'poster'].map((name) => node.getAttribute(name)).filter((value) => value && !/^(https:|#|data:)/.test(value)));
        const answers = await Promise.all([...new Set(local)].map(async (path) => [path, (await fetch(path!)).ok] as const));

        return { total: answers.length, missing: answers.filter(([, isFound]) => !isFound) };
    });
    expect(missing.total).toBeGreaterThan(8);
    expect(missing.missing).toEqual([]);
    expect(await page.locator('video').evaluate((node: HTMLVideoElement) => [node.autoplay, node.controls, node.paused])).toEqual([false, true, true]);
});

for (const { name, url } of pages) {
    for (const size of [[375, 812], [1440, 900]]) {
        for (const theme of ['light', 'dark'] as const) {
            test(`${name}, ${size[0]} px, ${theme}: Tab chega a todo controle, com o foco à vista`, async ({ page, browserName }) => {
                await open(page, url, size, theme, 'reduce');
                // No Safari do macOS, o Tab sozinho pula os links.
                const key = browserName === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
                await page.keyboard.press(key);
                await expect(page.locator('.skip')).toBeFocused();
                const selector = 'a[href], button:enabled, video';
                const total = await page.locator(selector).filter({ visible: true }).count();
                const seen = new Set<number>();

                for (let presses = 0; presses < 80 && seen.size < total; presses++) {
                    const focus = await page.evaluate(async (all) => {
                        // O WebKit só rola até o foco num temporizador depois da tecla: o setTimeout entra na fila atrás dele.
                        await new Promise((resolve) => setTimeout(() => requestAnimationFrame(resolve)));
                        const node = document.activeElement!;
                        const { left, top, right, bottom } = node.getBoundingClientRect();
                        const { outlineStyle, outlineColor } = getComputedStyle(node);
                        // O anel fica 2 a 4 px para fora: conta o que está pintado ali, no meio de cada lado, e não o fundo do controle.
                        const [x, y] = [(left + right) / 2, (top + bottom) / 2];
                        const papers = [[x, top - 3], [x, bottom + 3], [left - 3, y], [right + 3, y]].flatMap(([pointX, pointY]) => {
                            for (let each = document.elementFromPoint(pointX, pointY); each; each = each.parentElement) {
                                const { backgroundColor } = getComputedStyle(each);

                                if (backgroundColor !== 'rgba(0, 0, 0, 0)') {
                                    return [backgroundColor];
                                }
                            }

                            return [];
                        });

                        return { index: [...document.querySelectorAll(all)].indexOf(node), isVideo: node.matches('video'), isOnScreen: bottom > 0 && top < innerHeight, outlineStyle, outlineColor, papers, text: node.textContent!.trim() };
                    }, selector);

                    // O vídeo mostra o foco nos controles dele, que são do navegador.
                    if (focus.index >= 0 && !focus.isVideo) {
                        const ratio = focus.papers.length ? Math.min(...focus.papers.map((paper) => contrast(focus.outlineColor, paper))) : 0;
                        expect.soft(focus.outlineStyle === 'solid' && focus.isOnScreen, `foco à vista em "${focus.text}"`).toBe(true);
                        expect.soft(ratio, `contraste do anel de foco em "${focus.text}"`).toBeGreaterThanOrEqual(3);
                    }

                    focus.index >= 0 && seen.add(focus.index);
                    await page.keyboard.press(key);
                }

                expect(seen.size).toBe(total);
            });
        }
    }
}

test('os estados do design system mudam a guia de exemplo', async ({ page }) => {
    await open(page, pages[1].url, [768, 1024], 'light', 'reduce');

    for (const [button, load] of [['Enviando', '300'], ['Interrompido', '520'], ['Retomando', '772'], ['Conferido', '1024']]) {
        await page.getByRole('button', { name: button }).click();
        await expect(page.locator('#guia .stamp')).toHaveText(button);
        await expect(page.locator('#guia [data-load]')).toHaveText(load);
        expect(await page.evaluate(inspect, true), button).toEqual([]);
    }
});

test.describe('sem JavaScript', () => {
    test.use({ javaScriptEnabled: false, viewport: { width: 375, height: 812 } });

    test('a guia aparece conferida e os botões que dependem dele não', async ({ page }) => {
        await page.goto(siteUrl);
        await expect(page.locator('.stamp')).toHaveText('Conferido');
        await expect(page.locator('.seal code')).toBeVisible();
        await expect(page.locator('button').filter({ visible: true })).toHaveCount(0);
    });
});

// A prova de que a conferência pega o que promete: cada estrago precisa aparecer com o nome dele.
const damages: [problem: string, style: string][] = [
    ['rolagem lateral', '.foot { width: 1200px }'],
    ['texto fora da tela', '.waybill-head div p { width: 1200px; max-width: none }'],
    ['texto cortado', '.waybill-head div p { height: 20px; overflow: hidden }'],
    ['texto vaza da caixa', '.go { width: 60px; white-space: nowrap }'],
    ['palavra partida', '.steps p { width: 40px; overflow-wrap: anywhere }'],
    ['texto sobreposto', '.after-trip { position: relative; top: -30px }'],
    ['coberto', '.fold { position: relative } .fold::after { content: ""; position: absolute; inset: 0; z-index: 9 }'],
    ['alvo menor que 44 px', '.go { min-height: 0 !important }'],
    ['contraste', '.waybill-head div p { color: #8a94a6 }'],
    ['traço com menos de 3:1', '.run { border-color: #ffcc00 }'],
    ['movimento', 'h1 { animation: fall 9s !important }'],
    ['imagem quebrada', ''],
];

for (const [problem, style] of damages) {
    test(`a conferência acusa ${problem}`, async ({ page }) => {
        await open(page, siteUrl, [375, 812], 'light', 'reduce');

        if (style) {
            await page.addStyleTag({ content: style });
        } else {
            await page.evaluate(() => (document.images[0].src = 'data:image/png;base64,AAAA'));
        }

        const found = await page.evaluate(inspect, true);
        expect(found.filter((each) => each.includes(problem))).not.toEqual([]);
    });
}
