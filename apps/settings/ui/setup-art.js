/* goKeys' illustrations for the guided setup, and the one motion each page has.
 *
 * Contract (window.SetupArt) — ui-wire's setup.js mounts these:
 *
 *   const art = SetupArt.typing(host)         // host: any element; filled with the page's
 *   const art = SetupArt.behavior(host, cfg)  //   illustration (SVG, aria-hidden)
 *   const art = SetupArt.permissions(host, {granted, monitor})
 *   const art = SetupArt.ready(host, {vn})    //   returns { play(), stop() }
 *   const art = SetupArt.support(host)
 *
 *   play()  restarts the page's own motion (call when the page becomes visible,
 *           and again for "Xem lại"). stop() cancels it and empties the host.
 *   Nothing here takes the focus or the pointer, sets a timer, or touches the
 *   document outside the host. With prefers-reduced-motion the markup is the
 *   end state: the stylesheet runs no animation, so play() only remounts.
 *
 * Paint follows the approved Guided Setup A reference; the motion is
 * setup.css, one page per keyframe set. Transform and opacity only.
 */
(() => {
  "use strict";

const paths={
 star:'m12 2 3.05 6.17 6.81 1-4.93 4.8 1.17 6.8L12 17.55l-6.1 3.22 1.17-6.8-4.93-4.8 6.81-1Z',
 bubble:'M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-8l-6 4v-4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM7.5 9h9m-9 4h6',
 heart:'M20 5.8a5.7 5.7 0 0 0-8 .2 5.7 5.7 0 0 0-8-.2c-2.4 2.4-2.3 6.1.1 8.5L12 22l7.9-7.7c2.4-2.4 2.5-6.1.1-8.5Z',
 cup:'M3 5h14v8q0 6-7 6t-7-6ZM17 7h2q3 0 3 3t-5 4M3 22h14',
 arrow:'M4 12h15m-6-6 6 6-6 6',left:'M20 12H5m6-6-6 6 6 6',up:'M6 18 18 6M7 6h11v11',next:'m9 6 6 6-6 6',down:'m6 9 6 6 6-6',
 tick:'m4 12 5 5L20 6',key:'M3 5h18v14H3zM6 9h.1m4 0h.1m4 0h.1m4 0h.1M6 12h.1m4 0h.1m4 0h.1m4 0h.1M8 15h8',
 lock:'M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2Zm1 0V7a5 5 0 0 1 10 0v3m-5 4v3',
 pen:'M4 16 16 4q1-1 2 0l2 2q1 1 0 2L8 20l-5 1Zm10-10 4 4',grid:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',cmd:'M9 9V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3Z',
 change:'M3 8h17l-5-5m6 13H4l5 5',tune:'M3 6h3m5 0h10M3 18h10m5 0h3M6 6a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M13 18a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0',
 menu:'M3 5h18v14H3zM3 10h18m-6-2.5h3',moon:'M20 15a9 9 0 0 1-11-11 9 9 0 1 0 11 11Z',reset:'M4 10a8 8 0 1 1 1 7M4 4v6h6',close:'m6 6 12 12M6 18 18 6',
 wifi:'M2 8q10-8 20 0M6 12q6-5 12 0M10 16q2-1.5 4 0M12 19h.1',battery:'M2 6h18v12H2zm20 4v4M5 9h10v6H5Zm1 3h8',
 shield:'M12 2 3.5 6v6c0 4 4 8 8.5 10 4.5-2 8.5-6 8.5-10V6L12 2ZM8 12l3 3 5-6',
 plus:'M12 4v16M4 12h16',play:'M7 4v16l13-8z'
};
const svgURL=s=>'data:image/svg+xml;charset=utf-8,'+encodeURIComponent(s).replaceAll("'","%27");
const reactions=`<svg class="reactions" viewBox="0 0 370 320" aria-hidden="true">
 <g class="shine"><path d="M48 19Q50 36 63 37Q50 39 48 55Q45 39 33 37Q45 35 48 19"/><path d="M86 12Q88 23 97 24Q87 26 86 36Q84 26 75 24Q84 22 86 12"/><path d="M24 66Q26 75 33 76Q25 77 24 85Q23 77 15 76Q23 75 24 66"/></g>
 <g class="typingDots"><circle cx="252" cy="21" r="5"/><circle cx="270" cy="19" r="5"/><circle cx="288" cy="17" r="5"/></g>
 <g class="hearts"><path transform="translate(294 176) rotate(12) scale(1.25)" d="${paths.heart}"/><path transform="translate(321 148) rotate(-10) scale(.75)" d="${paths.heart}"/><path transform="translate(334 190) rotate(20) scale(.52)" d="${paths.heart}"/></g>
 </svg>`;
function keyArt(phase,method){
 const caps=(x,y,w,angle,label,blue=false)=>{
 const id=blue?'b':'w';
 const symbol=paths[label]&&['key','lock','shield','change','cmd','heart','star','bubble','cup'].includes(label);
 const color=blue?'#fff':'#36496e';
 const glyph=symbol?`<g transform="translate(24 16) scale(2.16)" stroke="${color}" fill="${label==='heart'?color:'none'}" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="${paths[label]}"/></g>`:
 `<text x="50" y="${label==='ế'?64:label.length>2?51:60}" font-family="system-ui" font-weight="500" font-size="${label==='ế'?65:label.length>2?22:label.length>1?35:53}" text-anchor="middle" fill="${color}">${label}</text>`;
 return `<g transform="translate(${x} ${y}) rotate(${angle}) scale(${w/100}) translate(-50 -50)" filter="url(#shadow)">
  <rect x="1" y="5" width="98" height="95" rx="23" fill="url(#${id}side)"/>
  <rect x="1" y="1" width="98" height="92" rx="22" fill="url(#${id}rim)"/>
  <rect x="6" y="2" width="88" height="80" rx="18" fill="url(#${id}top)" stroke="${blue?'#98bfff':'white'}" stroke-width="1"/>
  <path d="M8 64 Q11 80 26 81 H74 Q89 80 92 64" stroke="#fff" stroke-opacity=".28" fill="none"/>
  ${glyph}</g>`};
 const grad=(name,from,to)=>`<linearGradient id="${name}" x1="0" y1="0" x2=".1" y2="1"><stop stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient>`;
 const keys=phase===0?[[89,83,76,-13,'e'],[232,63,72,11,method==='vni'?'6':'e'],[279,194,78,16,method==='vni'?'1':'s'],[145,190,146,-8,'ế',true]]
 :[[95,105,100,-14,'star'],[256,85,85,11,'bubble'],[187,193,156,8,'heart',true]];
 return `<div class="art" aria-hidden="true">${keys.map(([x,y,w,a,key,b])=>`<img class="cap ${b?'keymain':''}" data-cap="${key}" data-x="${x}" data-y="${y}" data-w="${w}" data-angle="${a}" alt="" src="${svgURL(`<svg xmlns="http://www.w3.org/2000/svg" width="960" height="960" viewBox="-28 -28 156 156"><defs><filter id="shadow" x="-.6" y="-.5" width="2.2" height="2.4"><feDropShadow dx="0" dy="12" stdDeviation="9" flood-color="#193a9c" flood-opacity=".18"/><feDropShadow dx="0" dy="2" stdDeviation="1.4" flood-color="#082d95" flood-opacity=".17"/></filter>
 ${grad('bside','#2547ce','#102f95')}${grad('brim','#85acff','#2349ce')}${grad('btop','#598dff','#2556ed')}${grad('wside','#dfe8ff','#acbad9')}${grad('wrim','#fff','#d6e0f6')}${grad('wtop','#fff','#edf2ff')}</defs>${caps(50,50,100,0,key,b)}</svg>`)}">`).join('')}${phase===6?reactions:''}</div>`
}
function bay(){
return `<svg class="bay" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><defs>
<linearGradient id="sky" x1="0" x2="0" y2="1"><stop stop-color="#81b7b5"/><stop offset=".6" stop-color="#ece2c5"/><stop offset="1" stop-color="#78afaa"/></linearGradient>
<linearGradient id="mist" x1="0" x2="0" y2="1"><stop stop-color="#397275"/><stop offset="1" stop-color="#94b8ad"/></linearGradient>
<linearGradient id="sea" x1="0" x2=".2" y2="1"><stop stop-color="#c7d6bb"/><stop offset=".6" stop-color="#70aaa4"/><stop offset="1" stop-color="#418a88"/></linearGradient>
</defs><path fill="url(#sky)" d="M0 0h1440v900H0z"/><circle cx="484" cy="324" r="74" fill="#fff2ce"/>
<path fill="#9ebeb1" d="M0 180Q70 176 99 355T238 482Q251 375 302 371T376 483Q411 420 443 459T516 478Q574 347 630 379T704 502Q800 305 902 320T991 410Q1030 131 1220 191T1440 220V650H0Z"/>
<path fill="url(#mist)" d="M0 172Q140 131 170 270T252 488Q297 379 347 433T415 568H615Q670 500 713 515Q770 440 789 310T860 216Q943 217 950 352Q969 201 1066 218T1220 460L1440 380V636H0Z"/>
<path fill="#507f78" d="M0 430Q44 267 107 295T182 437Q210 414 234 451T264 554Q300 480 328 505T385 600H640Q696 444 750 485T855 587Q939 435 970 421T1050 511L1440 394V640H0Z"/>
<path fill="url(#sea)" d="M0 600h1440v300H0z"/><path fill="#225856" d="M0 336Q42 323 86 398T144 512Q200 522 214 580L274 628H0ZM1440 120Q1233 66 1168 296T941 573L815 657H1440Z"/>
<path fill="#113f40" d="M0 489Q37 512 63 576T170 657L0 673ZM1440 536Q1260 506 1203 651T985 841L861 900H1440Z"/>
<g fill="none" stroke="#f6f0ce" opacity=".58" stroke-width="2"><path d="M432 620h131m-200 24h185m-127 25h45m-185 49h204m-22 22h158m-234 62h-98m464-115h197m-793 78h109m393 63h125"/></g>
<g transform="translate(442 608)"><path d="M0 84h109l-18 13H19z" fill="#173d39"/><path d="M60 1v84" stroke="#303d31" stroke-width="3"/><path d="M57 3Q19 28 18 72L57 68Z" fill="#bb613d"/><path d="M66 21Q93 42 102 71H67Z" fill="#f4d89e"/><path d="M15 100h83l-41 5-21 26z" opacity=".2" fill="#265d59"/></g></svg>`;
}
const lightDefs=`<defs>
 <linearGradient id="milk" x1=".1" x2=".8" y2="1"><stop stop-color="#fff"/><stop offset="1" stop-color="#e9efff"/></linearGradient>
 <linearGradient id="edge" x1=".1" y1="0" x2=".9" y2="1"><stop stop-color="#dce5fa"/><stop offset=".5" stop-color="#b7c5e6"/><stop offset="1" stop-color="#879ccb"/></linearGradient>
 <linearGradient id="cobalt" x1="0" x2=".36" y2="1"><stop stop-color="#77a6ff"/><stop offset=".4" stop-color="#4178fa"/><stop offset="1" stop-color="#1e4cde"/></linearGradient>
 <linearGradient id="enamel" x1="0" y1="0" x2=".94" y2=".42"><stop stop-color="#396aeb"/><stop offset=".22" stop-color="#759fff"/><stop offset=".7" stop-color="#2953db"/><stop offset="1" stop-color="#143aba"/></linearGradient>
 <filter id="cast" x="-.5" y="-.5" width="2" height="2.3"><feDropShadow dx="1" dy="14" stdDeviation="13" flood-color="#123779" flood-opacity=".21"/><feDropShadow dy="3" stdDeviation="3" flood-color="#142d77" flood-opacity=".12"/></filter>
 <filter id="contact" x="-.7" y="-.6" width="2.4" height="2.4"><feDropShadow dy="4" stdDeviation="4" flood-color="#09266b" flood-opacity=".25"/></filter>
 </defs>`;
const illustration=(name,body,props='')=>`<svg class="art ${name}" viewBox="0 0 370 320" aria-hidden="true" ${props}>${lightDefs}${body}</svg>`;
const sheet=(width,height,blue=false)=>`<rect y="6" width="${width}" height="${height}" rx="20" fill="${blue?'#2045bc':'url(#edge)'}"/>
 <rect y="2" width="${width}" height="${height}" rx="20" fill="${blue?'#3760d5':'#d8e3f9'}"/>
 <rect x="1" y=".8" width="${width-2}" height="${height-2}" rx="19" fill="${blue?'url(#cobalt)':'url(#milk)'}" stroke="${blue?'#a6c7ff':'#fff'}" stroke-width="1.6"/>
 <g fill="${blue?'#dceaff':'#a0aed2'}" opacity=".9"><circle cx="22" cy="21" r="3.8"/><circle cx="35" cy="21" r="3.8"/><circle cx="48" cy="21" r="3.8"/></g>`;
function behaviorArt(cfg){
 return illustration('workspaces',`
 <g transform="translate(89 31) rotate(8 111 76)">
 <g class="farSheet" filter="url(#cast)">
 ${sheet(223,152,true)}
 <g fill="#fff" text-anchor="middle">
 <text x="108" y="62" font-size="35" font-weight="500" letter-spacing="-1.6" id="otherWord">${cfg.use_smart_switch_key?'Hello':cfg.modern_orthography?'Hoà':'Hòa'}</text>
 <rect x="181" y="13" width="26" height="23" rx="6" opacity=".22"/>
 <text x="194" y="30" font-size="15" font-weight="600" id="otherMode">${cfg.use_smart_switch_key?'E':'V'}</text></g>
 </g></g>
 <g transform="translate(45 123) rotate(-7 120 76)">
 <g class="frontSheet" filter="url(#cast)">
 ${sheet(245,155)}
 <rect x="201" y="13" width="26" height="23" rx="6" fill="#d7e4ff"/>
 <text x="214" y="30" fill="#214ada" text-anchor="middle" font-size="15" font-weight="600">V</text>
 <text x="48" y="111" fill="#1b3060" font-size="64" font-weight="600" letter-spacing="-3">Hoa</text>
 <path class="accentMark" d="M106 57l11 10" stroke="#265aec" stroke-width="7" stroke-linecap="round"/>
 <path class="caret" d="M183 55v62" stroke="#5286ff" stroke-width="3.8" stroke-linecap="round"/>
 </g></g>
 <g transform="translate(283 246)">
 <g class="powerBadge" filter="url(#contact)">
 <circle r="27" fill="url(#edge)" cy="4"/>
 <circle r="26" fill="url(#milk)" stroke="#fff" stroke-width="2"/>
 <circle class="powerLight" r="22" fill="url(#cobalt)"/>
 <path class="powerSymbol" d="M0-12v11M-7-8a11 11 0 1 0 14 0" fill="none" stroke-linecap="round" stroke-width="3.2"/>
 </g></g>`,`data-modern="${cfg.modern_orthography}" data-memory="${cfg.use_smart_switch_key}" data-power="${cfg.launch_at_login}"`);
}
/* The keyhole answers with either glyph: the monitor draws a keyboard behind the
 * lock, the accessibility grant draws the keyhole. */
function keyholeGlyph(monitor){
  return monitor
    ? '<rect x="136" y="156" width="86" height="55" rx="8"/><path d="M151 172h1m12 0h1m13 0h1m13 0h1m12 0h1m-55 12h1m12 0h1m13 0h1m13 0h1m12 0h1"/>'
    : '<circle cx="180" cy="181" r="15"/><path d="M180 196v18m-13 0h26"/>';
}

/* The seal answers with either glyph: the accessibility person, or the input
 * monitor when that permission is part of the grant. */
function sealGlyph(monitor){
  return monitor
    ? '<path d="M3 12h3l3-9 5 18 3-9h4"/>'
    : '<circle cx="12" cy="4.5" r="2.3" fill="#2254df" stroke="none"/><path d="M3 8q9 3 18 0m-9 2v4m0 0-5 7m5-7 5 7"/>';
}

function privacyArt(extra,granted){
 return illustration('vault',`
 <defs>
 <linearGradient id="steel" x1="0" x2="1"><stop stop-color="#8596c4"/><stop offset=".06" stop-color="#eff6ff"/><stop offset=".16" stop-color="#a1b6e1"/><stop offset=".27" stop-color="#fff"/><stop offset=".62" stop-color="#e2ebfb"/><stop offset=".8" stop-color="#fcffff"/><stop offset=".94" stop-color="#a6b7d8"/><stop offset="1" stop-color="#7487b5"/></linearGradient>
 <linearGradient id="rimLight" x1="0" y1="0" x2=".5" y2="1"><stop stop-color="white"/><stop offset="1" stop-color="#82b0ff" stop-opacity=".2"/></linearGradient>
 <linearGradient id="claspSide" x1="0" x2="1"><stop stop-color="#1b42c0"/><stop offset=".2" stop-color="#284fd6"/><stop offset="1" stop-color="#092c9b"/></linearGradient>
 </defs>
 <g transform="rotate(-8 180 162)">
 <g class="lockCase" filter="url(#cast)">
 <g class="shackle">
 <path d="M125 139V95a54 54 0 0 1 108 0v44" fill="none" stroke="#7e96c6" stroke-width="30"/>
 <path d="M125 139V94a54 54 0 0 1 108 0v45" fill="none" stroke="url(#steel)" stroke-width="28"/>
 <path d="M117 132V94a62 62 0 0 1 124 0v38" fill="none" stroke="white" stroke-opacity=".7" stroke-width="3"/>
 <path d="M134 140V94a45 45 0 0 1 90 0v46" fill="none" stroke="#667da9" stroke-opacity=".23" stroke-width="4"/>
 </g>
 <rect x="80" y="125" width="199" height="148" rx="39" fill="url(#claspSide)"/>
 <rect x="80" y="112" width="199" height="150" rx="39" fill="url(#enamel)"/>
 <rect x="82" y="113" width="194" height="142" rx="37" fill="url(#cobalt)" stroke="#81a4ff" stroke-width="1.5"/>
 <rect x="85" y="116" width="188" height="136" rx="34" fill="none" stroke="url(#rimLight)" stroke-width="1.7"/>
 <g class="keyhole" filter="url(#contact)">
 <g class="keyholeGlyph" fill="none" stroke="white" stroke-linecap="round" stroke-width="6">${keyholeGlyph(extra)}</g>
 </g></g></g>
 <g transform="translate(268 226) rotate(9)">
 <g class="seal" filter="url(#contact)">
 <rect x="-37" y="-32" width="74" height="74" rx="22" fill="url(#edge)"/>
 <rect x="-37" y="-37" width="74" height="74" rx="22" fill="url(#milk)" stroke="white" stroke-width="2"/>
 <g class="sealGlyph" transform="translate(-22 -22) scale(1.83)" fill="none" stroke="#2254df" stroke-width="2.1" stroke-linejoin="round" stroke-linecap="round">${sealGlyph(extra)}</g></g></g>`,`data-monitor="${extra}" data-unlocked="${granted}"`)
}
/* The permission as the place it is granted: the System Settings list with the
 * goKeys tile dropping into it, and the switch that finishes the job. `phase`
 * points at the half of the gesture that is next — `remove` for the old entry
 * in Giám sát đầu vào, where the row is there and the "–" button takes it out —
 * and the drawing with no motion is the finished one, so reduced motion loses
 * nothing. */
function systemArt(phase){
  const ghost=(y,w1,w2)=>`<rect x="150" y="${y}" width="${w1}" height="8" rx="4" fill="#cfdcf4"/>
   <rect x="150" y="${y+15}" width="${w2}" height="6" rx="3" fill="#e4ebf8"/>`;
  return illustration('system',`
 <g filter="url(#cast)"><rect x="26" y="40" width="318" height="240" rx="18" fill="url(#milk)"/></g>
 <rect x="26" y="40" width="318" height="240" rx="18" fill="none" stroke="url(#edge)"/>
 <g fill="#d9e2f5"><circle cx="48" cy="62" r="4"/><circle cx="62" cy="62" r="4"/><circle cx="76" cy="62" r="4"/></g>
 <rect x="152" y="57" width="66" height="10" rx="5" fill="#e6ecfa"/>
 <path d="M26 78h318" stroke="#e6ecfa" stroke-width="1.6"/>
 <rect x="44" y="94" width="86" height="172" rx="10" fill="#eff4ff"/>
 <rect x="56" y="106" width="52" height="7" rx="3.5" fill="#b9caec"/>
 <rect x="56" y="124" width="62" height="7" rx="3.5" fill="#dbe5f8"/>
 <rect x="56" y="140" width="46" height="7" rx="3.5" fill="#dbe5f8"/>
 <rect x="56" y="156" width="56" height="7" rx="3.5" fill="#dbe5f8"/>
 <rect x="142" y="94" width="186" height="26" rx="7" fill="#e3ebfb"/>
 <rect x="152" y="103" width="42" height="8" rx="4" fill="#bfd0ef"/>
 <rect x="142" y="128" width="186" height="50" rx="10" fill="#fff" stroke="#cfdcf4"/>
 <rect class="slot" x="150" y="138" width="30" height="30" rx="8" fill="#eaf1ff" stroke="#9fb8ea" stroke-width="1.6" stroke-dasharray="4 3"/>
 <rect x="190" y="143" width="56" height="8" rx="4" fill="#cddbef"/>
 <rect x="190" y="157" width="34" height="6" rx="3" fill="#e4ebf8"/>
 <rect x="142" y="184" width="186" height="38" rx="9" fill="#f4f8ff"/>${ghost(192,48,30)}
 <rect x="142" y="230" width="186" height="38" rx="9" fill="#f4f8ff"/>${ghost(238,62,36)}
 <g class="switch"><rect class="track" x="288" y="143" width="30" height="18" rx="9" fill="#c7d2e6"/>
   <circle class="knob" cx="297" cy="152" r="7" fill="#fff"/></g>
 <g class="minus"><rect class="ring" x="284" y="138" width="38" height="28" rx="10" stroke="#2759e6" stroke-width="1.6" fill="none" opacity="0"/>
   <rect x="288" y="141" width="30" height="22" rx="7" fill="#eef3ff" stroke="#2759e6" stroke-width="1.6"/>
   <path d="M297 152h12" stroke="#2759e6" stroke-width="2.2" stroke-linecap="round"/></g>
 <g class="tile"><rect x="150" y="138" width="30" height="30" rx="8" fill="url(#enamel)"/>
   <path d="M157 153c1.8-2.9 3.8-2.9 5.6 0s3.8 2.9 5.6 0" fill="none" stroke="#fff" stroke-width="2.2" stroke-linecap="round"/></g>
 <rect class="ringSlot" x="142" y="128" width="186" height="50" rx="10" fill="none" stroke="#2759e6" stroke-width="2" opacity="0"/>
`, `data-phase="${phase}"`);
}

function desktopArt(vn){
 const wallpaper=bay().replace('class="bay"','x="28" y="77" width="308" height="161"');
 return illustration('monitorArt',`
 <defs>
 <clipPath id="display"><rect x="28" y="55" width="308" height="184" rx="10"/></clipPath>
 <linearGradient id="stand" x1="0" x2="0" y2="1"><stop stop-color="#7389bc"/><stop offset=".52" stop-color="#c1d1ef"/><stop offset=".86" stop-color="#eef5ff"/><stop offset="1" stop-color="#a3b6df"/></linearGradient>
 <linearGradient id="metal"><stop stop-color="#a9bada"/><stop offset=".21" stop-color="#ebf1ff"/><stop offset=".67" stop-color="#d0def8"/><stop offset="1" stop-color="#a5bbe0"/></linearGradient>
 </defs>
 <g filter="url(#cast)">
 <path d="M146 237h72l3 32q1 10 18 14v6H125v-6q17-4 18-14Z" fill="url(#stand)"/>
 <rect x="122" y="282" width="120" height="9" rx="4" fill="url(#metal)"/>
 <rect x="17" y="47" width="330" height="210" rx="20" fill="url(#edge)"/>
 <rect x="17" y="43" width="330" height="207" rx="20" fill="url(#milk)" stroke="#fff" stroke-width="1.8"/>
 <rect x="27" y="54" width="310" height="186" rx="11" fill="#23325a"/>
 <g clip-path="url(#display)">
 <g class="screenOn">
 ${wallpaper}
 <rect x="28" y="55" width="308" height="25" fill="#f8fbff"/>
 <g fill="#96a7c8"><rect x="40" y="65" width="30" height="5" rx="2.5"/><rect x="77" y="65" width="20" height="5" rx="2.5"/></g>
 <g transform="translate(285 59) scale(.65)" stroke="#283c61" stroke-width="2.2" fill="none" stroke-linecap="round"><path d="${paths.wifi}"/></g>
 <g transform="translate(308 59) scale(.7)" stroke="#283c61" stroke-width="2" fill="none" stroke-linejoin="round"><path d="${paths.battery}"/></g>
 <path class="pointer" d="M237 132l5 31 7-7 8 13 5-4-8-12 11-1Z" fill="#1a2240" stroke="white" stroke-width="2" stroke-linejoin="round"/>
 </g></g></g>
 <g transform="translate(235 67)">
 <g class="magnifier" filter="url(#contact)">
 <circle cy="3" r="47" fill="url(#edge)"/>
 <circle r="47" fill="url(#milk)" stroke="white" stroke-width="2"/>
 <rect x="-31" y="-31" width="62" height="62" rx="16" fill="url(#cobalt)"/>
 <text class="modeGlyph" y="15" text-anchor="middle" font-weight="600" font-size="42" fill="#fff">${vn?'V':'E'}</text>
 </g></g>`);
}

  /* The three small icons the support rows use, from the same paths. */
  const icon = (name, size = 18) =>
    `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[name]}"/></svg>`;

  /* Keycap art places its caps on the illustration's 370x320 grid; the CSS
   * animates --seat, so the seat is set once, when the markup is made. */
  function seat(host) {
    for (const cap of host.querySelectorAll(".cap")) {
      const { x, y, w, angle } = cap.dataset;
      cap.style.width = (100 * w * 1.56) / 370 + "%";
      cap.style.left = (100 * (Number(x) + 10)) / 370 + "%";
      cap.style.top = (100 * (Number(y) + 6)) / 320 + "%";
      const end = `translate(-50%,-50%) rotate(${angle}deg)`;
      cap.style.setProperty("--seat", end);
      cap.style.transform = end;
    }
  }

  /* One controller per page. build(args) draws the whole page; update(args)
   * changes the drawing where it stands, so a setting that moves something (the
   * accent, the rear window, the badge) animates instead of being replaced;
   * place(args) seats the keycaps. play() draws again from the latest args, so a
   * value that changed while the art was away is drawn too. */
  function mount(host, name, page, initial) {
    if (!host || host.nodeType !== 1) return { play() {}, update() {}, stop() {} };
    let args = { ...initial };
    const render = () => {
      host.dataset.art = name;
      host.innerHTML = page.build(args);
      if (page.place) page.place(host, args);
    };
    render();
    return {
      play: render,
      update(next) {
        if (!next) return;
        // A pushed view arrives up to four times a second and usually carries
        // nothing this page draws (a new keys_seen, not a setting). Only a value
        // that changed may move the art, so the keys never replay while typing.
        const changed = Object.keys(next).some((key) => args[key] !== next[key]);
        args = { ...args, ...next };
        if (!changed) return;
        if (page.update) page.update(host, args);
        else render();
      },
      // Cancel the running answers first: a removed animation stops at once,
      // even on a browser that keeps working through the old nodes.
      stop() {
        for (const animation of host.getAnimations({ subtree: true })) animation.cancel();
        host.replaceChildren();
      },
    };
  }

  /* The two windows, the accent and the badge, changed where they stand. */
  function updateWorkspaces(host, cfg) {
    const art = host.querySelector("svg.art");
    if (!art) return;
    art.dataset.modern = String(Boolean(cfg.modern_orthography));
    art.dataset.memory = String(Boolean(cfg.use_smart_switch_key));
    art.dataset.power = String(Boolean(cfg.launch_at_login));
    const word = art.querySelector("#otherWord");
    if (word) word.textContent = cfg.use_smart_switch_key ? "Hello" : cfg.modern_orthography ? "Hoà" : "Hòa";
    const mode = art.querySelector("#otherMode");
    if (mode) mode.textContent = cfg.use_smart_switch_key ? "E" : "V";
  }

  window.SetupArt = {
    /* Typing style: the three keys press in order and form ế. A new method is a
     * new set of keys, so it is drawn again — the press is what changes. */
    typing(host, { method = "telex" } = {}) {
      return mount(
        host,
        "typing",
        { build: (state) => keyArt(0, state.method), place: seat },
        { method: method === "vni" ? "vni" : "telex" },
      );
    },
    /* Behavior: the two app windows separate, the accent moves, the badge wakes. */
    behavior(host, cfg = {}) {
      return mount(
        host,
        "behavior",
        { build: (state) => behaviorArt(state), update: updateWorkspaces },
        { ...DEFAULTS, ...cfg },
      );
    },
    /* Permissions: the lock closes over the wiring; the seal pins the grant. */
    permissions(host, { granted = false, monitor = false } = {}) {
      return mount(
        host,
        "permissions",
        {
          build: (state) => privacyArt(state.monitor, state.granted),
          update(el, state) {
            const vault = el.querySelector("svg.art");
            if (!vault) return;
            vault.dataset.unlocked = String(Boolean(state.granted));
            vault.dataset.monitor = String(Boolean(state.monitor));
            // Both glyphs are part of the grant's picture, so both follow it:
            // the result is what a fresh build would have drawn.
            const seal = el.querySelector(".sealGlyph");
            if (seal) seal.innerHTML = sealGlyph(state.monitor);
            const keyhole = el.querySelector(".keyholeGlyph");
            if (keyhole) keyhole.innerHTML = keyholeGlyph(state.monitor);
          },
        },
        { granted: Boolean(granted), monitor: Boolean(monitor) },
      );
    },
    /* The permission while Accessibility is missing: the list the tile is
     * dragged into, and the switch that ends it. `phase` is the half of the
     * gesture the page is pointing at right now. */
    system(host, { phase = "drag" } = {}) {
      return mount(
        host,
        "system",
        {
          build: (state) => systemArt(state.phase),
          update(el, state) {
            const picture = el.querySelector("svg.art");
            if (picture) picture.dataset.phase = ["switch", "remove"].includes(state.phase) ? state.phase : "drag";
          },
        },
        { phase: ["switch", "remove"].includes(phase) ? phase : "drag" },
      );
    },
    /* Ready: the monitor wakes and the loupe points at the menu-bar letter. */
    ready(host, { vn = true } = {}) {
      return mount(
        host,
        "ready",
        {
          build: (state) => desktopArt(state.vn),
          update(el, state) {
            const glyph = el.querySelector(".modeGlyph");
            if (glyph) glyph.textContent = state.vn ? "V" : "E";
          },
        },
        { vn: Boolean(vn) },
      );
    },
    /* Optional support: keycaps for the three ways to help, with its reactions.
     * Nothing here follows a setting, so an update never redraws it. */
    support(host) {
      return mount(host, "support", { build: () => keyArt(6), place: seat, update: () => {} }, {});
    },
    icon,
  };

  const DEFAULTS = { modern_orthography: false, use_smart_switch_key: false, launch_at_login: true };
})();
