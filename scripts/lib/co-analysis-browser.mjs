// The part of scripts/co-analysis-acceptance.mjs that uses the built desktop client in headless Chromium.
// The signing extension is a stand-in: it signs with a real key, outside the page, and asks nobody.

import path from 'node:path';

/** The mark's QUESTION_COLOUR as the picture of the page has it, after the view's own tone and glow. */
const MARK = '#96e3ba';

/** What is right of the panel. */
const GRAPH = { x: 600, y: 0, width: 1000, height: 720 };

/** How many pixels right of the panel have the colour of the mark. Counted in the page, which can read a PNG. */
async function markPixels(page) {
  const png = (await page.screenshot({ clip: GRAPH })).toString('base64');
  return page.evaluate(async ([data, colour]) => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))]));
    const { width, height } = image;
    const context = new OffscreenCanvas(width, height).getContext('2d');
    context.drawImage(image, 0, 0);
    const wanted = [1, 3, 5].map((i) => parseInt(colour.slice(i, i + 2), 16));
    const { data: pixels } = context.getImageData(0, 0, width, height);
    let found = 0;
    for (let i = 0; i < pixels.length; i += 4) {
      if (wanted.every((value, k) => Math.abs(pixels[i + k] - value) <= 3)) found += 1;
    }
    return found;
  }, [png, MARK]);
}

/** Read a question, give a verdict and look at the mark, as `who`. */
export async function useDesk({ chromium, front, who, evidence, candidate, id, run, check, same, note, hidden }) {
  const libraries = process.env.CHROMIUM_LIBRARIES;
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM,
    env: { ...process.env, ...(libraries && { LD_LIBRARY_PATH: libraries }) },
    args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
    page.setDefaultTimeout(60_000);
    const faults = [];
    page.on('pageerror', (error) => faults.push(error.message));
    const said = [];
    page.on('response', async (reply) => {
      if (new URL(reply.url()).pathname === `/api/candidates/${id}`) said.push(await reply.text().catch(() => ''));
    });
    await page.exposeFunction('signOutside', (event) => who.sign({ created_at: Math.floor(Date.now() / 1000), ...event }));
    await page.addInitScript((pubkey) => {
      window.nostr = { getPublicKey: async () => pubkey, signEvent: (event) => window.signOutside(event) };
      localStorage.setItem('nostr_user', JSON.stringify({ pubkey, isPowerUser: false }));
    }, who.pubkey);
    await page.goto(front);
    const shot = (name) => page.screenshot({ path: path.join(evidence, name) });
    const chip = page.getByTestId('questions-chip');
    await chip.waitFor().catch(async (error) => { await shot('fault.png'); throw error; });
    check('the chip appears for an Editor', true);
    await chip.click();
    const panel = page.getByTestId('questions-panel');
    const list = panel.getByRole('list', { name: 'Questions' });
    await list.waitFor();
    const text = () => panel.innerText();
    check('the panel has the label of an experiment', (await text()).includes('Experiment. No method has passed its test yet.'), await text());

    // As a person does: down the list, page by page, until the question is there.
    const entry = list.getByRole('button').filter({ hasText: candidate.question.pages[0] })
      .filter({ hasText: candidate.question.pages.at(-1) });
    const more = panel.getByRole('button', { name: 'More questions' });
    while (!(await entry.count()) && (await more.count())) {
      const had = await list.getByRole('button').count();
      await more.click();
      await page.waitForFunction((n) => document.querySelectorAll('[data-testid=questions-panel] ul[aria-label=Questions] button').length > n, had);
    }
    // The graph says which node was clicked with this event. Here it is said for it: no node is clicked.
    const select = (metadataId) => page.evaluate((id) => window.dispatchEvent(new CustomEvent('visionclaw:node-selected',
      { detail: id && { nodeId: '1', metadataId: id, metadata: {} } })), metadataId);
    await select(candidate.question.pages[0]);
    const about = panel.getByRole('button', { name: /^About this page/ });
    await about.click();
    const narrowed = await list.getByRole('button').allInnerTexts();
    check('with its page selected, the questions about the page are one press away and no others are shown',
      narrowed.length > 0 && narrowed.every((entryText) => entryText.includes(candidate.question.pages[0])) && (await entry.count()) > 0
        && (await about.innerText()).startsWith(`About this page (${narrowed.length}`), narrowed.join('\n'));
    await shot('about-page.png');
    await select(null);
    check('and all are back when it is let go', (await list.getByRole('button').count()) > narrowed.length && (await about.count()) === 0);
    await page.waitForTimeout(3000);
    const without = await markPixels(page);
    await entry.first().click();
    const wrong = panel.getByRole('button', { name: 'Wrong' });
    await wrong.waitFor();
    const blind = await text();
    const score = String(candidate.finding.score);
    const tells = ['How it was found', 'Score', score, run.run.generation, 'Verdicts'].filter((word) => blind.includes(word));
    check('the question is blind on the screen', !tells.length && blind.includes('Synthetic data'), `${tells}\n${blind}`);
    check('and in every byte the page was sent', said.length > 0 && !said.flatMap(hidden).length, said.flatMap(hidden).join());
    await page.waitForTimeout(3000);
    await shot('blind.png');
    await page.screenshot({ path: path.join(evidence, 'mark.png'), clip: GRAPH });
    const marked = await markPixels(page);
    check('the mark is drawn over the graph while the question is open', marked > without + 200, `${without} pixels before, ${marked} with it`);
    check('and the panel has no complaint about it', !/\(not in view\)|cannot be drawn/.test(blind), blind);

    await wrong.click();
    await panel.getByRole('button', { name: 'Give this verdict' }).click();
    await panel.getByText('How it was found').waitFor();
    const revealed = await text();
    check('after a verdict the method and the score are shown', revealed.includes(run.run.method.name) && revealed.includes(score), revealed);
    await panel.getByText('How it was found').evaluate((e) => e.scrollIntoView({ block: 'start' }));
    await shot('revealed.png');
    const wide = await panel.locator('dl').evaluateAll((lists) => lists.filter((l) => l.scrollWidth > l.clientWidth).length);
    same('and nothing of it runs out of its box', wide, 0);

    const view = await page.evaluate(() => {
      const canvas = document.querySelector('canvas');
      const gl = canvas?.getContext('webgl2');
      return { canvas: canvas && [canvas.width, canvas.height], webgl2: Boolean(gl) };
    });
    note(`the graph view: ${JSON.stringify(view)}`);
    await panel.getByRole('button', { name: 'All questions' }).click();
    await list.waitFor();
    await page.waitForTimeout(1500);
    const after = await markPixels(page);
    check('and is gone when the question is closed', after < without + 50, `${without} pixels before, ${after} after`);
    check('the page threw no error', !faults.length, faults.join('\n'));
  } finally {
    await browser.close();
  }
}
