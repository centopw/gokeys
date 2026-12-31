// The one state a page's own script cannot make: a real pointer resting on one
// row while the keyboard is on another. checks/webkit.swift rests the pointer,
// so :hover is real; nothing on the person's screen moves.
//
// The guide's rule: a parked pointer must never override keyboard navigation, so
// one row answers — never two. This checks the keycaps (--react) and the two
// reactions (opacity), in both directions: with the keyboard elsewhere hover is
// dead, and with no focus the pointer answers again.
(async () => {
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const row = (kind) => document.querySelector(`.supportLink[data-kind="${kind}"]`);
  const cap = (selector) => {
    const node = document.querySelector(selector);
    return node ? getComputedStyle(node).getPropertyValue("--react").trim() || "none" : "missing";
  };
  const opacity = (selector) => {
    const node = document.querySelector(selector);
    return node ? Number(getComputedStyle(node).opacity) : -1;
  };
  const read = {
    star: () => cap('.cap[data-cap="star"]'),
    bubble: () => cap('.cap[data-cap="bubble"]'),
    cup: () => cap(".keymain"),
    shine: () => opacity(".setup-art .shine"),
    dots: () => opacity(".setup-art .typingDots"),
    focused: () => document.activeElement?.dataset?.kind ?? "",
  };
  const faults = [];
  const expect = (name, want, why) => {
    const saw = read[name]();
    if (saw !== want) faults.push(`${why} (saw ${JSON.stringify(saw)}, want ${JSON.stringify(want)})`);
  };
  const point = (x, y) => webkit.messageHandlers.pointer.postMessage({ x, y });
  // Refuses to go on if the pointer did not land: a hover check that never
  // hovered must not report green.
  const rest = async (kind) => {
    const box = row(kind).getBoundingClientRect();
    await point(box.left + box.width / 2, box.top + box.height / 2);
    await sleep(120);
    if (!row(kind).matches(":hover")) throw new Error(`the pointer did not hover the ${kind} row`);
  };
  try {
    for (let tick = 0; tick < 200 && document.querySelectorAll("#support-page .supportLink").length < 2; tick += 1) {
      await sleep(50);
    }
    if (!row("star") || !row("bubble")) throw new Error("the support page never mounted");
    document.activeElement?.blur();
    row("bubble").scrollIntoView({ block: "center" });
    await sleep(120);
    expect("star", "none", "a keycap answers with nothing chosen");
    expect("bubble", "none", "a keycap answers with nothing chosen");

    // The pointer rests on "Gửi góp ý", the keyboard is on "Tặng sao".
    await rest("bubble");
    row("star").focus({ preventScroll: true }); // the pointer's row must not move
    await sleep(250);
    expect("focused", "star", "the keyboard is not on the row this check put it on");
    expect("star", "toss", "the focused row's keycap does not answer");
    expect("bubble", "none", "a parked pointer answers while the keyboard is on another row");
    expect("cup", "none", "the coffee keycap answers with nothing on it");
    expect("shine", 1, "the focused row's sparks do not answer");
    expect("dots", 0, "the parked pointer's typing dots answer too");

    // Lift the keyboard: the pointer answers again, and alone.
    document.activeElement?.blur();
    await sleep(150);
    await rest("bubble");
    await sleep(250);
    expect("bubble", "sayHi", "the pointer's keycap stops answering once the keyboard leaves");
    expect("star", "none", "the row the pointer left still answers");

    // Away from every row: nothing answers.
    await point(4, 4);
    await sleep(300);
    expect("bubble", "none", "a keycap answers with the pointer away");
    expect("dots", 0, "a reaction stays up with the pointer away");
  } catch (error) {
    faults.push(error.message);
  }
  const pre = document.createElement("pre");
  pre.id = "controls-report";
  pre.textContent = JSON.stringify({ checks: [{ name: "hover", pass: !faults.length, why: faults.join("; ") }] });
  document.body.append(pre);
})();
