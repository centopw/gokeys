"use strict";
// Guided Setup A is a local reference. All preferences and grants live in this page.
const metric=(el,name)=>parseFloat(getComputedStyle(el).getPropertyValue(name));
const defaults=JSON.parse(document.querySelector('#config').textContent);


// Keep the real DOM focus and the goKeys indicator together, including in WebKit.
const focusStops='button:not(:disabled),input:not(:disabled),textarea:not(:disabled),a[href],summary,iframe:not([inert])';
const editable='input:not([type]),input[type=text],textarea';
const keyboardMode=()=>document.documentElement.dataset.input==='keyboard';
let indicated=null;
function showFocus(el){
 indicated?.removeAttribute('data-ring');
 indicated=null;
 if(!el?.matches?.(focusStops)||el.matches('iframe'))return;
 if(!keyboardMode()&&!el.matches(editable))return;
 indicated=el;el.setAttribute('data-ring','');
}
function inputMode(kind){
 if(document.documentElement.dataset.input===kind)return;
 document.documentElement.dataset.input=kind;
 showFocus(document.activeElement);
}
inputMode('keyboard');
function focusControl(target,scroll=false){
 const el=typeof target==='string'?document.querySelector(target):target;
 if(!el||!el.isConnected||el.disabled)return;
 el.focus({preventScroll:true});
 if(scroll)el.scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'});
 if(document.activeElement===el)showFocus(el);
}
document.addEventListener('focusin',e=>showFocus(e.target));
document.addEventListener('focusout',e=>{if(e.target===indicated)showFocus(null)});
window.addEventListener('blur',()=>showFocus(null));
window.addEventListener('focus',()=>showFocus(document.activeElement));
document.addEventListener('pointerdown',()=>inputMode('pointer'),true);
// A moving pointer can preview a support action. A parked one must not override Tab.
document.addEventListener('pointermove',e=>{
 if(keyboardMode()&&(!indicated||e.movementX||e.movementY)&&e.target.closest('.supportLink'))inputMode('pointer');
});
document.addEventListener('click',e=>{
 if(!e.detail)return;
 const target=e.target.closest('button,a[href],summary,input[type=radio],input[type=checkbox]');
 if(target&&!target.disabled&&target!==document.activeElement)focusControl(target);
},true);
document.addEventListener('keydown',e=>{
 if(e.isComposing||e.key==='Process')return;
 if(e.key==='Tab'||e.key==='Escape'||(!e.metaKey&&!e.altKey&&!e.ctrlKey&&e.key.length>0))inputMode('keyboard');
 if(e.altKey||e.ctrlKey||e.metaKey)return;
 const el=e.target;
 if(e.key==='Tab'){
 // Include buttons even when the host skips them. Leave both document boundaries open.
 const stops=[...document.querySelectorAll(focusStops)].filter(n=>n.tabIndex>=0&&n.getClientRects().length&&!n.closest('[inert],[hidden]')&&!n.matches('input[type=radio]:not(:checked)'));
 const at=stops.indexOf(el);
 if(at<0&&el!==document.body)return;
 const next=stops[at+(e.shiftKey?-1:1)];
 if(!next||next.matches('iframe'))return;
 e.preventDefault();focusControl(next,true);
 return;
 }
 if(el.matches('.side nav .navbtn')&&['ArrowUp','ArrowDown','Home','End'].includes(e.key)){
 const items=[...el.parentElement.querySelectorAll('.navbtn')];
 const index=items.indexOf(el)+(e.key==='ArrowUp'?-1:1);
 e.preventDefault();
 focusControl(items[e.key==='Home'?0:e.key==='End'?items.length-1:(index+items.length)%items.length],true);
 }
 if(el.matches('[role=switch]')&&e.key==='Enter'){
 e.preventDefault();if(!e.repeat)el.click();
 }
},true);


// A single select-only combobox for the application and review controls.
function picker(key,label,items,value,review=false){
 const id=review?'size':'pick-'+key.replaceAll('.','-');
 const selected=items.find(([k])=>k===value)??items[0];
 const shown=review&&selected[0]!=='auto'?selected[0].replace('x',' × '):selected[1];
 return `<button type="button" id="${id}" class="picker" role="combobox" aria-label="${esc(label)}" aria-controls="${id}-list" aria-expanded="false" aria-haspopup="listbox" ${review?'':'data-key="'+key+'"'} value="${esc(selected[0])}"><span class="pickerFace"><span class="pickerValue">${esc(shown)}</span>${icon('down',15)}</span></button>
 <div id="${id}-list" role="listbox" aria-label="${esc(label)}" class="optionList" hidden>${items.map(([k,text],n)=>`<div role="option" id="${id}-opt-${n}" data-value="${esc(k)}" aria-selected="${k===selected[0]}"><span>${esc(text)}</span>${icon('tick',16)}</div>`).join('')}</div>`;
}
let openPicker=null;
function closePicker(){
 if(!openPicker)return;
 const {button,list}=openPicker;
 openPicker=null;
 list.hidden=true;
 list.querySelector('.pointed')?.classList.remove('pointed');
 button.setAttribute('aria-expanded','false');
 button.removeAttribute('aria-activedescendant');
 button.after(list);
}
function revealPicker(button){
 if(openPicker?.button===button)return openPicker;
 closePicker();
 const list=button.nextElementSibling;
 const options=[...list.children];
 const slot={button,list,options,at:0,word:'',time:0};
 openPicker=slot;
 focusControl(button);
 button.setAttribute('aria-expanded','true');
 // Keep the menu in the preview's coordinate space, outside scroll panes and transformed artwork.
 (button.closest('.review')||document.body).append(list);
 list.hidden=false;
 const inset=parseFloat(getComputedStyle(list).paddingRight);
 const language=button.closest('.rows')?.querySelector('.lang');
 // Align to the control column when the menu overlaps the language switch.
 const column=language?language.offsetWidth+2*inset:0;
 list.style.minWidth=Math.max(column,button.offsetWidth,button.dataset.key==='modern_orthography'?156:168)+'px';
 list.style.maxHeight='none';
 const b=button.firstElementChild.getBoundingClientRect(),pad=metric(list,'--gk-menu-edge'),gap=metric(list,'--gk-menu-gap');
 const below=innerHeight-b.bottom-gap-pad,above=b.top-gap-pad;
 const up=list.offsetHeight>below&&above>below;
 list.dataset.up=String(up);
 list.style.maxHeight=Math.max(metric(list,'--gk-target'),up?above:below)+'px';
 list.style.left=Math.round(Math.max(pad,Math.min(innerWidth-list.offsetWidth-pad,b.right+inset-list.offsetWidth)))+'px';
 list.style.top=Math.round(up?b.top-gap-list.offsetHeight:b.bottom+gap)+'px';
 markOption(options.findIndex(o=>o.getAttribute('aria-selected')==='true'));
 return slot;
}
function markOption(index){
 const p=openPicker;
 p.options[p.at].classList.remove('pointed');
 p.at=Math.max(0,Math.min(p.options.length-1,index));
 const option=p.options[p.at];
 option.classList.add('pointed');
 p.button.setAttribute('aria-activedescendant',option.id);
 const inset=metric(p.list,'--gk-menu-inset');
 const top=option.offsetTop-inset,bottom=option.offsetTop+option.offsetHeight+inset;
 if(top<p.list.scrollTop)p.list.scrollTop=top;
 else if(bottom>p.list.scrollTop+p.list.clientHeight)p.list.scrollTop=bottom-p.list.clientHeight;
}
function chooseOption(option){
 const {button,options}=openPicker;
 for(const item of options)item.setAttribute('aria-selected',item===option);
 const changed=button.value!==option.dataset.value;
 button.value=option.dataset.value;
 button.querySelector('.pickerValue').textContent=button.id==='size'&&button.value!=='auto'?button.value.replace('x',' × '):option.textContent;
 closePicker();
 focusControl(button);
 if(changed)button.dispatchEvent(new Event('change',{bubbles:true}));
}
document.addEventListener('pointerdown',e=>{
 if(!openPicker)return;
 if(openPicker.list.contains(e.target)){if(e.target.closest('[role=option]'))e.preventDefault()}
 else if(!openPicker.button.contains(e.target))closePicker();
},true);
document.addEventListener('pointermove',e=>{
 if(!openPicker)return;
 const option=e.target.closest('[role=option]');
 if(option&&openPicker.list.contains(option)&&!option.classList.contains('pointed'))markOption(openPicker.options.indexOf(option));
});
document.addEventListener('click',e=>{
 const button=e.target.closest('.picker');
 if(button){if(openPicker?.button===button)closePicker();else revealPicker(button);return}
 const option=e.target.closest('[role=option]');
 if(option&&openPicker?.list.contains(option))chooseOption(option);
});
const lookup=s=>s.normalize('NFD').replace(/\p{Mark}/gu,'').toLowerCase().replaceAll('đ','d');
document.addEventListener('keydown',e=>{
 const button=e.target.closest('.picker');if(!button)return;
 const key=e.key,opened=openPicker?.button===button;
 if(key==='Tab'){closePicker();return}
 if(key==='Escape'&&!opened)return;
 if(e.metaKey||e.ctrlKey)return;
 const search=key.length===1&&!e.altKey&&key!==' ';
 if(!search&&!['Enter',' ','Escape','ArrowDown','ArrowUp','Home','End','PageDown','PageUp'].includes(key))return;
 e.stopPropagation();e.preventDefault();
 if(key==='Escape'){closePicker();return}
 const p=revealPicker(button);
 if(search){
 const fresh=e.timeStamp-p.time>650;
 const char=lookup(key);
 p.word=fresh||p.word===char?char:p.word+char;p.time=e.timeStamp;
 const start=p.at+(p.word.length===1?1:0);
 for(let j=0;j<p.options.length;j++){
 const i=(j+start)%p.options.length;
 if(lookup(p.options[i].textContent).startsWith(p.word)){markOption(i);break}
 }
 }else if(key==='Home'||key==='PageUp')markOption(0);
 else if(key==='End'||key==='PageDown')markOption(p.options.length-1);
 else if(opened&&(key==='Enter'||key===' '||e.altKey&&key==='ArrowUp')){if(!e.repeat)chooseOption(p.options[p.at])}
 else if(opened&&key.startsWith('Arrow'))markOption(p.at+(key==='ArrowUp'?-1:1));
},true);
document.addEventListener('focusout',e=>{if(openPicker?.button===e.target)closePicker()});
document.addEventListener('scroll',e=>{if(openPicker&&e.target!==openPicker.list)closePicker()},true);
window.addEventListener('blur',closePicker);
window.addEventListener('resize',closePicker);


const esc=v=>String(v).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const $=s=>document.querySelector(s);
let engine;
function convert(config,raw,bulk=false){
 if(!raw)return '';
 engine??=new WebAssembly.Instance(new WebAssembly.Module(Uint8Array.from(atob(document.querySelector('#typing-engine').textContent),c=>c.charCodeAt(0)))).exports;
 const data=new TextEncoder().encode(JSON.stringify([config,raw]));
 const ptr=engine.reserve(data.length);new Uint8Array(engine.memory.buffer,ptr,data.length).set(data);
 const len=engine.run(+bulk);
 return new TextDecoder().decode(new Uint8Array(engine.memory.buffer,engine.output(),len));
}
function appStart(scene,theme){
 const html=document.documentElement;html.lang='vi';html.dataset.option='A';html.dataset.theme=theme;
 const cfg=JSON.parse(JSON.stringify(defaults));
 const scenes=['method','prefs','access','ready','settings','panel','support','donation'];
 let raw='',dirty=false,step=scenes.indexOf(scene);
 if(step===-1)step=0;
 let access=step>=3?'granted':'missing',tab='main';
 const sample=()=>cfg.method==='vni'?'Tie61ng Vie65t':'Tieengs Vieetj';
 const chord=()=>storedChordLabel(cfg.switch_key_status);
 const press=(action,text,cls='quiet',attr='')=>`<button class="${cls}" data-do="${action}" ${attr}>${text}</button>`;
 let outerStep=step,closed=false,waiting=false;
 if(scene==='partial'){step=2;access='partial';waiting=true}
 const isVN=()=>cfg.language==='vietnamese';
 const granted=()=>access==='granted';
 const method=()=>METHODS.find(m=>m[0]===cfg.method)[1];
 const hint=()=>chord()==='chưa đặt'?'Chọn V hoặc E trên thanh menu để đổi ngôn ngữ.':'Nhấn '+chord()+' để đổi giữa tiếng Việt và tiếng Anh.';
 const read=k=>k.split('.').reduce((obj,key)=>obj[key],cfg);
 const row=(name,body,detail='',cls='')=>`<div class="row ${cls}"><div class="name">${name}${detail?`<small>${detail}</small>`:''}</div>${body}</div>`;
 const toggle=(key,label,detail='')=>`<label class="row"><span class="name">${label}${detail?`<small>${detail}</small>`:''}</span><input role="switch" type="checkbox" data-key="${key}" ${read(key)?'checked':''}></label>`;
 const pick=(key,label,opts,selected=String(read(key)))=>picker(key,label,opts,selected);
 const select=(key,label,opts)=>row(label,pick(key,label,opts));
 const language=()=>`<div class="lang ${isVN()?'':'en'}" role="radiogroup" aria-label="Ngôn ngữ">${LANGS.map(([k,t])=>`<label><input type="radio" name="language" value="${k}" ${cfg.language===k?'checked':''}><span>${t}</span></label>`).join('')}</div>`;
 const hk=(field='switch_key_status')=>press('record-'+field,`<span class="keyFace">${storedChordLabel(cfg[field])==='chưa đặt'?'Đặt phím':esc(storedChordLabel(cfg[field]))}</span>`,'hotkey',`aria-label="${HOTKEYS[field]} · ${storedChordLabel(cfg[field])}"`);
 const recordRow=(field='switch_key_status')=>row(HOTKEYS[field],hk(field),'','chordrow')+`<p role="status" class="recordmsg small" id="msg-${field}"></p>`;
 const orthography=()=>select('modern_orthography','Đặt dấu',[['false','Hòa, Thúy'],['true','Hoà, Thuý']]);
 const prefs=()=>`<div class="rows">${recordRow()}${orthography()}${toggle('use_smart_switch_key','Nhớ ngôn ngữ từng ứng dụng')}${toggle('launch_at_login','Khởi động cùng máy')}</div>`;
 const priv='goKeys đọc phím để ghép dấu và nhập chữ vào ứng dụng khác. Nội dung chỉ được xử lý trên máy, không lưu lại.';
 const rights=()=>`<div class="rights">${step===4?`<p>${priv}</p>`:''}<div class="rows">
 ${row('Trợ năng',access==='missing'?'<small>Chưa bật</small>':`<small class="ok">${icon('tick',16)} Đã bật</small>`)}
 ${row('Giám sát đầu vào',`<small class="${waiting?'attention':''}">${waiting?'Cần bật':granted()?'Đã kiểm tra':'Nếu macOS yêu cầu'}</small>`)}</div>
 ${waiting?'<p class="small">Máy này cần thêm quyền Giám sát đầu vào. Mở mục này và bật goKeys.</p>':''}
 <details class="help"><summary>Đã bật nhưng vẫn chưa gõ được?</summary><p class="small">Trong Trợ năng, xoá goKeys khỏi danh sách, thêm lại từ Ứng dụng rồi bật công tắc. Kiểm tra cả Giám sát đầu vào nếu macOS yêu cầu.</p></details></div>`;
 // The preview owns no OS handles. Its granted state changes only with the simulated switch.
 let listed=false, macOpen=false, permissionOn=false, alsoMonitor=new URLSearchParams(location.search).get('monitor')==='1';
 const variant=()=>waiting?'Giám sát đầu vào':'Trợ năng';
 const warning=(compact=false)=>`<section class="missing ${compact?'slim':''}" role="status">
 <div class="missingtext">${icon('lock',20)}<div><div class="warningtitle">${waiting?'Thiếu quyền Giám sát đầu vào':'Chưa cấp quyền Trợ năng'}</div><p>${compact?'Chưa thể gõ trong ứng dụng khác.':'Bạn vẫn có thể gõ thử tại đây. Bật goKeys trong '+variant()+' để gõ trong ứng dụng khác.'}</p></div></div>
 ${press('open-mac','Mở Cài đặt '+icon('up',15),compact?'openlink':'primary')}</section>`;
 const mRow=(glyph,label,active=false)=>`<div class="osItem ${active?'current':''}"><span>${icon(glyph,16)}</span>${label}</div>`;
 const macView=()=>`<div class="osScene">
 ${bay()}
 <div class="macBoard">
 <div class="osBanner"><div id="macCue"></div></div>
 <div class="osWindow">
 <div class="osSide" aria-hidden="true">
 ${lights}
 <div class="osName">Cài đặt hệ thống</div>
 ${mRow('wifi','Wi-Fi')}${mRow('tune','Cài đặt chung')}${mRow('grid','Màn hình nền')}${mRow('shield','Quyền riêng tư & Bảo mật',true)}${mRow('key','Bàn phím')}
 </div>
 <div class="osBody">
 <div class="osPath">Quyền riêng tư &amp; Bảo mật ${icon('next',14)}</div>
 <h1 id="system-title" tabindex="-1">${variant()}</h1>
 <p>${waiting?'Cho phép các ứng dụng sau theo dõi đầu vào từ bàn phím.':'Cho phép các ứng dụng sau điều khiển máy Mac của bạn.'}</p>
 <div id="appList" role="group" aria-label="Danh sách ứng dụng"></div>
 <div class="osBottom"><span>${icon('lock',14)}Mô phỏng macOS</span></div>
 </div></div>
 <svg class="pointerArrow" aria-hidden="true" fill="none" stroke-linecap="round" stroke-linejoin="round">
 <defs><clipPath id="arrowTrace"><rect id="guideReveal" fill="white" x="-60" width="920"/></clipPath></defs>
 <g clip-path="url(#arrowTrace)"><path class="borderArrow"/><path class="innerArrow"/></g></svg>
 </div>
 </div>`;
 const dragIcon=()=>`<button id="dragIcon" data-do="insert" class="grab" aria-label="Thêm goKeys vào danh sách" title="Kéo hoặc bấm để thêm goKeys"><img alt="goKeys" src="${appIcon}" draggable="false"></button>`;
 function macGuide(){
 const done=permissionOn;
 if(done)return `<div class="cueIcon"><svg class="releaseLock" aria-hidden="true" viewBox="0 0 32 32" width="30" height="30" fill="none" stroke="currentColor" stroke-width="2.7" stroke-linecap="round"><path class="releaseHook" d="M9 17v-6a7 7 0 1 1 14 0v6"/><rect x="6" y="15" width="20" height="15" rx="4" fill="currentColor" stroke="none"/><path class="lockCheck" d="m12 22 3 3 5-5" stroke="var(--gk-sidebar)" stroke-linejoin="round"/></svg></div><div class="guideCopy" role="status"><h2>Đã bật ${variant()}</h2></div>${press('leave','Quay lại goKeys '+icon('arrow',16),'primary')}`;
 const title=listed?'Bật công tắc của goKeys':'Kéo goKeys vào danh sách';
 const note=listed?'Bấm vào công tắc được đánh dấu bên dưới.':'Kéo biểu tượng bên trái vào vùng màu xanh.';
 return `${listed?`<div class="cueIcon">${logo}</div>`:dragIcon()}<div class="guideCopy" aria-live="polite"><h2>${title}</h2><p>${note}</p></div>${press('leave',icon('close',17),'iconbtn','aria-label="Đóng hướng dẫn"')}`;
 }
 const appEntry=()=>listed?`<label class="row appEntry ${permissionOn?'enabled':'highlight'}" id="goRow">${brand}<input type="checkbox" role="switch" aria-label="Bật goKeys trong ${variant()}" id="allow" ${permissionOn?'checked':''}></label>`:
 `<button class="droparea" data-do="insert" aria-label="Thêm goKeys vào đây">${icon('plus',22)}Thả goKeys vào đây</button>`;
 function arrow(){
 if(!macOpen||permissionOn||!$('.pointerArrow')||!$('#appList')?.firstChild)return;
 const c=$('.macBoard').getBoundingClientRect();
 const pane=$('.osWindow').getBoundingClientRect(),banner=$('.osBanner').getBoundingClientRect();
 const src=(listed?$('.osBanner'):$('#dragIcon')).getBoundingClientRect();
 const tgt=$(listed?'#allow':'.droparea').getBoundingClientRect();
 const fromX=(listed?src.right-34:src.left+src.width/2)-c.left;
 const fromY=banner.bottom-c.top+1;
 const toY=tgt.top-c.top+tgt.height/2;
 const toX=(listed?tgt.right+8:tgt.left+13)-c.left;
 const x=listed?pane.right-c.left+8:toX-29;
 const end=listed?1:-1;
 const d=`M ${fromX} ${fromY} C ${fromX} ${fromY+32} ${x} ${fromY+12} ${x} ${(toY+fromY)/2} Q ${x} ${toY} ${toX} ${toY} m ${10*end} -8 l ${-10*end} 8 l ${10*end} 8`;
 for(const p of document.querySelectorAll('.pointerArrow path'))p.setAttribute('d',d);
 const mask=$('#guideReveal');
 mask.setAttribute('y',fromY-6);mask.setAttribute('height',toY-fromY+22);
 const phase=listed?'switch':'drag';
 if(mask.dataset.revealed!==phase){
 mask.dataset.revealed=phase;
 motion(mask,[{transform:'scaleY(.02)'},{transform:'scaleY(1)'}]);
 }
 }
 function refreshMac(focus=false){
 const board=$('.macBoard');
 board.dataset.phase=permissionOn?'on':listed?'switch':'drag';
 $('#macCue').innerHTML=macGuide();
 $('#appList').innerHTML=appEntry()+`<div class="listFoot">${listed?press('remove','<span aria-hidden="true">−</span>','iconbtn','aria-label="Xoá goKeys khỏi danh sách"'):press('insert',icon('plus',16),'iconbtn','aria-label="Thêm goKeys"')}<small>${listed?'1 ứng dụng':'Chưa có ứng dụng'}</small></div>`;
 if($('#dragIcon'))bindDrag($('#dragIcon'));
 arrow();
 if(focus)focusControl(listed?'#allow':'#dragIcon');
 }
 function updateMacCheck(){
 permissionOn=$('#allow').checked;
 $('.macBoard').dataset.phase=permissionOn?'on':'switch';
 $('#macCue').innerHTML=macGuide();
 $('#goRow').classList.toggle('enabled',permissionOn);
 $('#goRow').classList.toggle('highlight',!permissionOn);
 if(permissionOn)$('#guideReveal').dataset.revealed='';
 if(permissionOn&&keyboardMode())focusControl('.osBanner .primary');
 arrow();
 }
 function insert(from=$('#dragIcon img')?.getBoundingClientRect()){
 if(listed||!macOpen)return;
 listed=true;refreshMac(true);
 const logo=$('#goRow .logo');
 if(!from||!logo)return;
 const to=logo.getBoundingClientRect();
 const dx=from.left-to.left+(from.width-to.width)/2,dy=from.top-to.top+(from.height-to.height)/2;
 motion(logo,[{transform:`translate(${dx}px,${dy}px) scale(${from.width/to.width})`},{transform:'translate(0,0) scale(1)'}]);
 }
 function bindDrag(el){
 let active=null,suppress=false;
 el.onpointerdown=e=>{
 if(e.button!==0||!e.isPrimary)return;
 el.setPointerCapture(e.pointerId);
 active={x:e.clientX,y:e.clientY,dragged:false,id:e.pointerId};
 suppress=false;
 };
 function hit(e){
 const t=$('#appList').getBoundingClientRect();
 return e.clientX>=t.left&&e.clientX<=t.right&&e.clientY>=t.top&&e.clientY<=t.bottom;
 }
 el.onpointermove=e=>{
 if(!active||e.pointerId!==active.id)return;
 const dx=e.clientX-active.x,dy=e.clientY-active.y;
 if(!active.dragged&&Math.hypot(dx,dy)<4)return;
 active.dragged=true;
 el.classList.add('dragging');
 el.firstElementChild.style.transform=`translate(${dx}px,${dy}px) scale(1.07)`;
 $('#appList').classList.toggle('target',hit(e));
 };
 function finish(e,aborted){
 if(!active||active.id!==e.pointerId)return;
 const dropped=active.dragged&&!aborted&&hit(e);suppress=active.dragged;active=null;
 const from=dropped?el.firstElementChild.getBoundingClientRect():null;
 el.classList.remove('dragging');el.firstElementChild.style.transform='';
 $('#appList').classList.remove('target');
 if(dropped)insert(from);
 else if(suppress&&!aborted){$('.guideCopy p').textContent='Thả biểu tượng vào vùng màu xanh hoặc bấm để thêm.';}
 }
 el.onpointerup=e=>finish(e,false);el.onpointercancel=el.onlostpointercapture=e=>finish(e,true);
 el.onclick=e=>{if(suppress&&e.detail!==0){e.preventDefault();e.stopPropagation();suppress=false}};
 }
 function openMac(takeFocus=true){
 closePicker();
 macOpen=true;closed=false;permissionOn=false;
 if(waiting)listed=true;
 root.innerHTML=macView();html.dataset.scene='mac';
 refreshMac();
 if(takeFocus)focusControl(listed?'#allow':'#dragIcon');
 window.scrollTo(0,0);emitStep();
 document.fonts.ready.then(arrow);$(".osBanner").addEventListener("animationend",arrow,{once:true});
 }
 function leaveMac(){
 macOpen=false;
 if(permissionOn){
 const needMore=!waiting&&alsoMonitor;
 waiting=needMore;access=waiting?'partial':'granted';permissionOn=false;
 if(step<3)step=needMore?2:3;
 }
 const backTo=step===2?'[data-do=next]':step===4&&tab==='sys'?'[data-do=access]':'[data-do=open-mac]';
 paint('backward',granted()?landing():backTo);emitStep();
 }
 window.addEventListener('resize',arrow);


 const choices=()=>`<div class="choices" role="radiogroup" aria-label="Kiểu gõ">${METHODS.slice(0,2).map(([m,label])=>`<label class="choice">${label}<input type="radio" name="method" value="${m}" ${cfg.method===m?'checked':''}><small>${m==='vni'?'tie61ng':'tieengs'} → tiếng</small></label>`).join('')}</div>`;
 const typing=()=>`<div class="composer"><label for="raw" class="small">Gõ thử</label><div class="entry"><input id="raw" aria-label="Gõ thử" spellcheck="false" autocomplete="off" maxlength="80" placeholder="Gõ thử ở đây" value="${esc(dirty?raw:sample())}">${icon('arrow',18)}<output for="raw" aria-live="polite">${esc(convert(cfg,dirty?raw:sample()))}</output></div></div>`;
 const repo='https://github.com/centopw/gokeys';
 let savedSettings=null;
 const supportItem=(glyph,title,detail,target)=>{
 const text=`${icon(glyph,21)}<span>${title}<small>${detail}</small></span>${icon(target?'up':'next',16)}`;
 return target?`<a class="supportLink" data-kind="${glyph}" href="${target}" target="_blank" rel="noopener noreferrer">${text}</a>`:press('give',text,'supportLink','data-kind="cup"');
 };
 const support=()=>`<div class="content supportIntro">
 <div class="intro"><h1 tabindex="-1">Ủng hộ goKeys</h1>
 <p>Nếu goKeys giúp bạn gõ tiếng Việt dễ hơn, bạn có thể góp sức để bộ gõ ngày càng tốt hơn.</p></div>
 <div class="supportList">
 ${supportItem('star','Tặng sao trên GitHub','Giúp nhiều người biết đến goKeys.',repo)}
 ${supportItem('bubble','Gửi góp ý','Báo lỗi hoặc đề xuất tính năng trên GitHub.',repo+'/issues')}
 ${supportItem('cup','Mời một ly cà phê','Ủng hộ qua VietQR bằng ứng dụng ngân hàng.')}
 </div></div>`;
 const donation=()=>`<div class="content qrContent">
 <div class="intro"><h1 tabindex="-1">Mời một ly cà phê</h1>
 <p>Quét mã VietQR bên dưới. Bạn tự nhập số tiền ủng hộ trong ứng dụng ngân hàng.</p></div>
 <figure class="bankSample">
 <div class="matrix"><b>Viet<span>QR</span></b><img src="sample-vietqr.png" width="245" height="245" alt="VietQR mẫu của goKeys, chỉ chứa văn bản minh họa"></div>
 <figcaption>${icon('shield',16)}Mã mẫu · Không thể chuyển tiền</figcaption>
 </figure></div>`;
 const supportFoot=()=>{
 const back=step===6&&savedSettings?'':press('prev',icon('left',16)+' Quay lại');
 const finish=savedSettings?press('return-settings',icon('tune',16)+' Về cài đặt','primary'):press('next','Mở menu '+icon('arrow'),'primary');
 return `<div class="foot supportFoot">${back}${finish}</div>`;
 };
 function backFromSupport(){
 if(step===7)go(6,'[data-do=give]');
 else go(savedSettings?4:3);
 }

 const advance=()=>press('next',step===2&&!granted()?'Mở Cài đặt '+icon('up',16):'Tiếp tục '+icon('arrow'),'primary');
 const foot=()=>`<div class="foot">${step===0?press('skip','Để sau'):step===3?press('settings','Mọi cài đặt'):press('prev',icon('left',16)+' Quay lại')}${step===2&&!granted()?press('skip','Để sau','quiet later'):''}${advance()}</div>`;
 const progress=()=>step>=6?'<div class="step">Tuỳ chọn</div>':`<div class="step">${step<3?`<span>Bước ${step+1}/3</span><div class="progress">${[0,1,2].map(n=>`<i class="${n<=step?'on':''}"></i>`).join('')}</div>`:`<span class="ok">${icon('tick')} Hoàn tất</span>`}</div>`;
 const intro=()=>`<div class="intro"><h1 tabindex="-1">${['Chọn kiểu gõ','Thói quen gõ',waiting?'Cấp thêm quyền':'Quyền truy cập','Sẵn sàng gõ'][step]}</h1><p>${['Gõ thử ngay tại đây, chưa cần cấp quyền.','Chọn phím tắt và cách goKeys hoạt động.',priv,hint()][step]}</p></div>`;
 const success=()=>`<div class="rows">${row('Thanh menu',press('panel',`<span class="badge">${isVN()?'V':'E'}</span>`,'iconbtn','aria-label="Mở menu goKeys"'),'Chọn biểu tượng để đổi kiểu gõ.') }${row('Kiểu gõ',method())}</div>`;
 const content=()=>`<div class="content">${intro()}${[()=>choices()+typing(),prefs,rights,()=>success()+typing()][step]()}</div>`;
 const caption=()=>step>=6?'Cảm ơn bạn!':[cfg.method==='vni'?'e + 6 + 1':'e + e + s',chord()==='chưa đặt'?'Đặt phím':chord(),waiting?'Giám sát đầu vào':'Trợ năng',isVN()?'V':'E'][step]+icon('arrow',20)+['ế','Việt / Anh','Bật goKeys',isVN()?'Tiếng Việt':'Tiếng Anh'][step];
 const sceneGraphic=()=>step===1?behaviorArt(cfg):step===2?privacyArt(waiting,granted()):step===3?desktopArt(isVN()):step===7?coffeeArt():keyArt(step,cfg.method);
 function motion(el,frames,token='--gk-move'){
 if(!el||matchMedia('(prefers-reduced-motion:reduce)').matches)return;
 const vars=getComputedStyle(html);
 el.animate(frames,{duration:parseFloat(vars.getPropertyValue(token)),easing:vars.getPropertyValue(token==='--gk-move'?'--gk-travel':'--gk-ease')});
 }
 function updateWorkspaces(){
 const art=$('.workspaces');if(!art)return;
 art.dataset.modern=cfg.modern_orthography;
 art.dataset.memory=cfg.use_smart_switch_key;
 art.dataset.power=cfg.launch_at_login;
 $('#otherMode').textContent=cfg.use_smart_switch_key?'E':'V';
 $('#otherWord').textContent=cfg.use_smart_switch_key?'Hello':cfg.modern_orthography?'Hoà':'Hòa';
 }
 function updateMode(){
 const letter=isVN()?'V':'E',screen=$('.modeGlyph'),badge=$('.badge');
 if(screen){
 screen.textContent=letter;
 $('.caption').innerHTML=caption();
 motion(screen,[{opacity:.15,transform:'translateY(-13px) scaleY(.68)'},{transform:'translateY(2px) scaleY(1.05)'},{transform:'none',opacity:1}],'--gk-enter');
 }
 if(badge){
 badge.textContent=letter;
 motion(badge,[{transform:'rotateY(80deg)'},{transform:'rotateY(0deg)'}],'--gk-feedback');
 }
 rawInput();
 }
 function arrangeCaps(){
 for(const el of document.querySelectorAll('.art .cap')){
 const {x,y,w,angle}=el.dataset;
 el.style.width=100*w*1.56/370+'%';
 el.style.left=100*(Number(x)+10)/370+'%';
 el.style.top=100*(Number(y)+6)/320+'%';
 const end=`translate(-50%,-50%) rotate(${angle}deg)`;
 el.style.setProperty('--seat',end);el.style.transform=end;
 }
 }
 function tapCap(el){
 if(!el)return;
 for(const a of el.getAnimations())a.cancel();
 const t=el.style.transform;
 motion(el,[{transform:t},{transform:t+' translateY(5%) scale(.94)'},{transform:t}],'--gk-feedback');
 }

 const guide=()=>`<div class="flowA"><div class="illustration">${lights}${sceneGraphic()}<div class="caption">${caption()}</div></div><div class="steps"><div class="head">${brand}${progress()}</div>${step===7?donation():step===6?support():content()}${step>=6?supportFoot():foot()}</div></div>`;
 const toolbar=()=>`<div class="menuBar">${step===5?press('menu',`<span class="badge">${isVN()?'V':'E'}</span>`,'barButton',`aria-expanded="${!closed}" aria-label="Menu goKeys"`):`<span class="badge">${isVN()?'V':'E'}</span>`}${icon('wifi')}${icon('battery',22)} <span>9:41</span></div>`;
 const desk=body=>`<div class="desk">${bay()}${toolbar()}${closed?'':`<div class="pop">${body}</div>`}</div>`;

 let phrases=[['vn','Việt Nam'],['hn','Hà Nội'],['cty','công ty']];
 let apps=[['Ghi chú','vietnamese'],['Safari','vietnamese'],['Visual Studio Code','english']];
 let original='Chào buổi sáng, Việt Nam!';
 const sections=[['main','key','Bộ gõ'],['text','pen','Gõ tắt'],['apps','grid','Ứng dụng'],['shortcuts','cmd','Phím tắt'],['conv','change','Chuyển mã'],['sys','tune','Hệ thống']];
 const status=()=>granted()?`<span class="ok"><i></i>Đang hoạt động</span>`:press('access',icon('lock',16)+(waiting?'Kiểm tra quyền':'Cấp quyền'),'status');
 const tryMenu=()=>press('panel',icon('menu')+'Thanh menu','quiet');
 const panelLink=(n,value='')=>press('tab-'+sections[n][0],icon(sections[n][1])+sections[n][2]+`<small>${value}</small>`+icon('next',16),'panelLink');
 const panel=()=>desk(`<div class="head"><div><small>${granted()?'Đang gõ trong':'Chờ cấp quyền'}</small><h1 tabindex="-1">Ghi chú</h1></div>${hk()}</div>
 <div class="panelbody">${granted()?'':warning(true)}${language()}<p id="msg-switch_key_status" class="recordmsg small" role="status"></p>
 <div class="rows">${select('method','Kiểu gõ',METHODS)}${select('encoding','Bảng mã',ENCODINGS)}
 </div>
 <div class="links">${panelLink(1,phrases.length+' mục')}${panelLink(2,apps.length+' mục')}</div></div>
 <div class="foot">${brand}${press('settings','Mọi cài đặt'+icon('next',16),'openlink')}</div>`);
 const advanced=()=>`<details class="advanced"><summary>Tuỳ chọn nâng cao ${icon('down',16)}</summary>
 ${toggle('restore_if_wrong_spelling','Khôi phục từ sai') }${toggle('free_mark','Bỏ dấu tự do')}${toggle('upper_case_first_char','Viết hoa đầu câu')}${toggle('quick_telex','Gõ nhanh Telex','cc → ch, gg → gi, nn → ng')}${toggle('quick_start_consonant','Phụ âm đầu nhanh')}${toggle('quick_end_consonant','Phụ âm cuối nhanh')}</details>`;
 const typingRows=()=>`<div class="rows">${row('Ngôn ngữ',language())}${select('method','Kiểu gõ',METHODS)}${select('encoding','Bảng mã',ENCODINGS)}${orthography()}${toggle('spell_checking','Kiểm tra chính tả')}${advanced()}</div>`;
 const shortcuts=()=>`<div class="rows">${recordRow()}${recordRow('convert_hotkey')}${toggle('temp_off_spelling','Giữ ⌃ để tạm tắt chính tả')}${toggle('temp_off_open_key','Giữ ⌘ để tạm tắt bộ gõ')}</div>`;
 const macros=()=>`<div class="rows">${toggle('use_macro','Dùng gõ tắt')}${toggle('auto_caps_macro','Viết hoa theo cách gõ','VN → VIỆT NAM')}${toggle('use_macro_in_english_mode','Dùng cả khi gõ tiếng Anh')}</div>
 <form class="pair" id="add" novalidate><input required aria-label="Viết tắt" name="short" maxlength="12" placeholder="hcm"><input required aria-label="Thay bằng" name="long" maxlength="80" placeholder="Hồ Chí Minh"><button class="openlink">${icon('plus',16)}Thêm</button></form><p class="small" id="macroWarn" role="alert"></p>
 <div class="rows">${phrases.map(([k,v],i)=>row(`<strong>${esc(k)}</strong> ${icon('arrow',15)} ${esc(v)}`,press('delete-'+i,icon('close',17),'iconbtn',`aria-label="Xoá ${esc(k)}"`),'','phrase')).join('')}</div>`;
 const appList=()=>`<div class="rows">${toggle('use_smart_switch_key','Nhớ ngôn ngữ từng ứng dụng','Ví dụ, dùng tiếng Việt trong Ghi chú và tiếng Anh khi viết mã.')}${toggle('remember_encoding','Nhớ bảng mã từng ứng dụng')}</div>
 <div class="rows">${apps.map(([n,v],i)=>row(n,pick('app'+i,n,APP_MODES,v))).join('')}</div>`;
 const system=()=>`<div class="rows">${toggle('launch_at_login','Khởi động cùng máy')}${toggle('show_icon_on_dock','Hiện trên Dock')}${toggle('gray_icon','Biểu tượng đơn sắc trên thanh menu')}</div>
 ${row('Quyền truy cập',status())}
 ${!granted()?rights():''}${press('start',icon('reset',16)+'Xem lại hướng dẫn','openlink')}`;
 const converter=()=>`<div class="rows">${select('convert.from','Bảng mã gốc',ENCODINGS)}${select('convert.to','Chuyển sang',ENCODINGS)}${select('convert.case','Kiểu chữ',CASES)}${toggle('convert.remove_marks','Xoá dấu')}</div><div class="convert"><label>Văn bản gốc<textarea id="source" maxlength="2000">${esc(original)}</textarea></label><label>Kết quả<textarea id="result" readonly>${esc(convert(cfg,original,true))}</textarea></label></div>`;
 const pages=[typingRows,macros,appList,shortcuts,converter,system];
 const nav=()=>`<nav aria-label="Cài đặt"><i class="navMarker" aria-hidden="true"></i>${sections.map(([key,i,t])=>press('tab-'+key,icon(i)+t,'navbtn',tab===key?'aria-current="page"':'')).join('')}</nav>`;
 const settings=()=>{
 const index=sections.findIndex(t=>t[0]===tab);
 const page=`<div class="settingsPage"><div class="top"><h1 tabindex="-1">${sections[index][2]}</h1>${tryMenu()}</div>${!granted()?warning():''}${tab==='main'?typing():''}${pages[index]()}</div>`;
 return `<div class="settings layoutA"><div class="side">${lights}${brand}${nav()}<div class="sideend">${press('support',icon('heart')+'Ủng hộ goKeys','navbtn supportNav')}${granted()?status():`<span class="status alert"><i></i>Thiếu quyền</span>`}</div></div><div class="main">${page}</div></div>`;
 };

 function showRecord(message=''){
 if(step===1&&$('.workspaces')){
 $('.workspaces').classList.toggle('isListening',recorder.active);
 const label=$('.caption');
 if(recorder.active)label.textContent=recorder.label;else label.innerHTML=caption();
 }
 for(const field of Object.keys(HOTKEYS)){
 const btn=$(`[data-do="record-${field}"]`);
 if(!btn)continue;
 const active=recorder.field===field;
 btn.classList.toggle('listening',active);
 btn.setAttribute('aria-label',HOTKEYS[field]+' · '+(active?recorder.label:storedChordLabel(cfg[field])));
 btn.firstElementChild.textContent=active?recorder.label:storedChordLabel(cfg[field])==='chưa đặt'?'Đặt phím':storedChordLabel(cfg[field]);
 $('#msg-'+field).textContent=active?message||recorder.note:'';
 }
 }
 const recorder=createRecorder({onChange:()=>showRecord(),onRefuse:showRecord,onClear:(field)=>{cfg[field]=0xfe0000fe;if(step!==1)paint('setting','[data-do=record-'+field+']')},
 onSave:(packed,field)=>{
 if(Object.keys(HOTKEYS).some(k=>k!==field&&(cfg[k]&4095)===(packed&4095))){
 recorder.start(field);showRecord('Phím này đã dùng cho thao tác khác.');return;
 }
 cfg[field]=packed;if(step!==1)paint('setting','[data-do=record-'+field+']');
 }});
 function rawInput(){const input=$('#raw');if(input){input.value=dirty?raw:sample();$('output').textContent=convert(cfg,input.value);}}
 function result(){if($('#result'))$('#result').value=convert(cfg,original,true);}
 function emitStep(){
 const scene=macOpen?'mac':step===4&&!granted()?'missing':step===2&&waiting?'partial':scenes[step];
 if(parent!==window)parent.postMessage({type:'scene',scene},'*');
 }
 function animateNav(rail,dy){
 if(dy)motion(rail,[{transform:'translateY('+dy+'px)'},{transform:'translateY(0)'}]);
 }
 function paint(motion='',focus=''){
 closePicker();
 macOpen=false;
 const oldTab=$('.side nav .navbtn[aria-current]')?.offsetTop;
 const oldScroll=window.scrollY, prior=$('.main')?.scrollTop||0;
 const openAdvanced=$('.advanced')?.open;
 html.dataset.scene=scenes[step];
 if(step===4&&savedSettings){
 root.replaceChildren(savedSettings.view);
 $('.main').scrollTop=savedSettings.scroll;
 $('.side').scrollTop=savedSettings.sideScroll;
 savedSettings=null;
 focus='.supportNav';
 }else root.innerHTML=step===4?settings():step===5?panel():guide();
 arrangeCaps();
 const target=$('.side nav .navbtn[aria-current]');
 if(target){
 const rail=$('.navMarker');
 rail.style.top=target.offsetTop+'px';rail.style.height=target.offsetHeight+'px';
 if(motion==='navigate'&&oldTab!==undefined)animateNav(rail,oldTab-target.offsetTop);
 }
 const tray=$('.barButton'),menu=$('.desk .pop');
 if(tray&&menu)menu.style.setProperty('--anchor',(tray.offsetLeft+tray.offsetWidth/2-menu.offsetLeft)+'px');
 if(motion)root.firstElementChild.classList.add(motion);
  if(motion==='navigate'&&$('.side nav'))$('.navbtn[aria-current]')?.scrollIntoView({block:'nearest',inline:'nearest'});
 if(motion==='setting'){
 if(openAdvanced&&$('.advanced'))$('.advanced').open=true;
 window.scrollTo(0,oldScroll);if($('.main'))$('.main').scrollTop=prior;
 }else if(motion)window.scrollTo(0,0);
 if(focus)focusControl(focus,true);
 if(motion&&step!==outerStep){emitStep();outerStep=step}
 }
 function landing(){
 return ['.choice input:checked','.chordrow .hotkey','[data-do=next]','[data-do=next]',
 granted()?'.navbtn[aria-current]':'.missing [data-do=open-mac]',
 granted()?'.lang input:checked':'.missing [data-do=open-mac]',
 '.supportLink','[data-do=prev]'][step];
 }
 function go(newStep,destination){
 const was=step;step=newStep;closed=false;
 paint(step<was&&(was<4||was>=6&&step!==5)?'backward':'forward',destination||landing());
 }
 root.oninput=e=>{
 if(e.target.id==='raw'){dirty=true;raw=e.target.value;
 const out=$('output'),val=convert(cfg,raw);out.textContent=val;
 if(e.data&&e.data.length===1&&$('.art')){
 const match=[...document.querySelectorAll('.cap')].filter(c=>c.dataset.cap===e.data.toLowerCase());
 if(match.length)tapCap(match[raw.toLowerCase().endsWith('ee')?match.length-1:0]);
 if(val.toLowerCase().endsWith('ế'))tapCap($('.keymain'));
 }}
 if(e.target.closest('#add')){
 $('#macroWarn').textContent='';
 for(const input of document.querySelectorAll('#add [aria-invalid]')){
 input.removeAttribute('aria-invalid');input.removeAttribute('aria-describedby');
 }
 }
 if(e.target.id==='source'){original=e.target.value;result()}
 };
 root.addEventListener('focusin',e=>{if(e.target.id==='raw'&&!dirty)e.target.select()});
 root.onchange=e=>{
 const el=e.target;
 if(el.id==='allow'){updateMacCheck();return}
 if(el.name==='method'){cfg.method=el.value;rawInput();
 if($('.art')){$('.art').outerHTML=keyArt(0,cfg.method);arrangeCaps();$('.caption').innerHTML=caption()}
 }else if(el.name==='language'){
 cfg.language=el.value;
 $('.lang').classList.toggle('en',!isVN());
 if(document.activeElement.matches('.lang input'))focusControl(el);
 updateMode();
 }else if(el.dataset.key){
 const k=el.dataset.key;const v=el.type==='checkbox'?el.checked:k==='modern_orthography'?el.value==='true':el.value;
 if(k.startsWith('app'))apps[+k.slice(3)][1]=v;
 else if(k.startsWith('convert.'))cfg.convert[k.slice(8)]=v;
 else cfg[k]=v;
 rawInput();result();
 if(step===1)updateWorkspaces();
 }
 };
 root.onsubmit=e=>{
 e.preventDefault();
 const form=e.target,short=form.elements.short.value.trim(),val=form.elements.long.value.trim();
 const duplicate=phrases.some(([k])=>k===short);
 if(!short||!val||duplicate){
 const input=!short||duplicate?form.elements.short:form.elements.long;
 $('#macroWarn').textContent=duplicate?'Từ này đã có trong danh sách.':!short?'Nhập từ viết tắt.':'Nhập nội dung thay thế.';
 input.setAttribute('aria-invalid','true');input.setAttribute('aria-describedby','macroWarn');
 focusControl(input,true);return;
 }
 phrases.unshift([short,val]);paint('setting','#add input');
 };
 root.addEventListener('pointerdown',e=>{if(recorder.active&&!e.target.closest('.hotkey'))recorder.blur()});
 window.addEventListener('blur',()=>recorder.blur());
 document.addEventListener('keydown',e=>{
 if(e.key==='Tab'){recorder.blur();return}
 if(e.isComposing||e.defaultPrevented)return;
 if(step>=6&&e.key==='Escape'){e.preventDefault();if(!e.repeat)backFromSupport();return}
 if(openPicker||recorder.keydown(e))return;
 if(macOpen){if(e.key==='Escape'){e.preventDefault();leaveMac()}return;}
 if(step>=3&&step<6&&granted()&&!e.repeat&&cfg.switch_key_status!==0xfe0000fe){
 const key=KEYCODES[keyOfCode(e.code)];
 if(key!==undefined&&(modifierBitsOf(e)|key)===(cfg.switch_key_status&0xfff)){
 e.preventDefault();cfg.language=isVN()?'english':'vietnamese';
 const el=$('.lang input[value="'+cfg.language+'"]');
 if(el){el.checked=true;el.dispatchEvent(new Event('change',{bubbles:true}))}
 else updateMode();
 return;
 }
 }
 if(e.key==='Escape'&&step===5){closed=!closed;paint('opening',closed?'.barButton':landing());return}
 if(e.code==='Comma'&&e.metaKey&&step===5){e.preventDefault();go(4)}
 });
 document.addEventListener('keyup',e=>recorder.keyup(e));
 root.onclick=e=>{
 const link=e.target.closest('a.supportLink');
 if(link){
 const key=$('[data-cap="'+link.dataset.kind+'"]');
 if(!matchMedia('(prefers-reduced-motion:reduce)').matches){
 const style=getComputedStyle(html);
 const motion=link.dataset.kind==='star'?' rotate(-17deg) scale(1.12)':' translateY(-10%) rotate(-8deg)';
 const rest=key.style.transform;
 key.animate([rest,rest+motion,rest].map(transform=>({transform})),{duration:parseFloat(style.getPropertyValue('--gk-move')),easing:style.getPropertyValue('--gk-ease')});
 }
 return;
 }
 const el=e.target.closest('[data-do]');if(!el)return;
 const what=el.dataset.do;
 if(what.startsWith('record-')){if(recorder.active){recorder.cancel();return}recorder.start(what.slice(7));return}
 recorder.blur();
 if(what==='next'){
 if(step===2&&!granted()){openMac();return}
 go(step===3?6:step>=6?5:step+1)
 }else if(what==='prev'){if(step>=6)backFromSupport();else go(step-1,'[data-do=next]')}
 else if(what==='support'){
 savedSettings={view:root.firstElementChild,scroll:$('.main').scrollTop,sideScroll:$('.side').scrollTop};
 go(6);
 }
 else if(what==='give')go(7);
 else if(what==='return-settings')go(4);
 else if(what==='menu'){closed=!closed;paint('opening',closed?'.barButton':landing())}
 else if(what==='start')go(0);
 else if(what==='skip'||what==='settings'){tab='main';go(4)}
 else if(what==='panel')go(5);
 else if(what==='access'||what==='open-mac')openMac();
 else if(what==='leave')leaveMac();
 else if(what==='insert')insert();
 else if(what==='remove'){permissionOn=false;listed=false;refreshMac(true);}
 else if(what.startsWith('tab-')){
 tab=what.slice(4);
 if(step!==4){go(4);return}
 paint('navigate','.navbtn[aria-current]');
 }else if(what.startsWith('delete-')){const index=+what.slice(7);
 phrases.splice(index,1);
 paint('setting',phrases.length?'[data-do=delete-'+Math.min(index,phrases.length-1)+']':'#add input')}
 else if(!isNaN(what))go(+what);
 };
 function jump(scene,direct=false){
 recorder.blur();savedSettings=null;tab='main';macOpen=false;listed=false;waiting=false;access='missing';
 if(['mac','listed','enabled','monitor','monitor-on'].includes(scene)){
 step=2;waiting=scene==='monitor'||scene==='monitor-on';if(waiting)access='partial';listed=scene!=='mac';openMac(!direct);
 if(scene==='enabled'||scene==='monitor-on'){$('#allow').checked=true;updateMacCheck()}
 return
 }
 const requested=scene==='partial'?2:scene==='missing'?4:scene==='denied-panel'?5:scenes.indexOf(scene);
 if(requested<0)return;
 if(requested===2){waiting=scene==='partial';access=waiting?'partial':'missing';listed=waiting}
 else if(requested>=3&&scene!=='missing'&&scene!=='denied-panel'){access='granted'}
 if(direct){step=requested;outerStep=requested;paint()}else{go(requested);emitStep()}
 }
 if(parent!==window)window.addEventListener('message',e=>{
 if(e.source!==parent||!e.data)return;
 const {type,theme,scene}=e.data;
 if(type==='scheme'&&['light','dark'].includes(theme)){html.dataset.theme=theme;return}
 if(type==='monitor'){alsoMonitor=!!e.data.on;return}
 if(type==='jump'){inputMode(e.data.keyboard?'keyboard':'pointer');jump(scene)}
 });
 jump(scene,true);
}

// Review toolbar and window sizing.

const root=document.querySelector('#root');
const query=new URLSearchParams(location.search);
const screens=[['method','Typing style'],['prefs','Behavior'],['access','Permissions'],['mac','Mac guide'],['missing','Missing access'],['partial','Extra access'],['monitor','Input Monitoring'],['denied-panel','Menu without access'],['listed','Switch off'],['enabled','Switch on'],['ready','Ready'],['support','Support'],['settings','Settings'],['panel','Menu bar']];
const sceneIds=[...screens.map(([k])=>k),'monitor-on','donation'];
const theme=query.get('theme')==='dark'?'dark':'light';
const current=sceneIds.includes(query.get('screen'))?query.get('screen'):'method';
if(query.has('option')){
 appStart(current,theme)
}else{
 root.innerHTML=`<section class="review onlyA">
 <div class="studio"><div class="identity">${brand}<span>Guided setup</span></div>
 <div class="choicesBar">${screens.filter(([id])=>!['partial','monitor','denied-panel','listed','enabled'].includes(id)).map(([id,label])=>`<button data-stage="${id}">${label}</button>`).join('')}</div>
 <div class="actions"><button class="restart" title="Replay setup" aria-label="Replay setup">${icon('reset',18)}</button><button class="mode" title="Dark mode" aria-label="Dark mode" aria-pressed="${theme==='dark'}">${icon('moon',19)}</button></div></div>
 <div class="canvas"><iframe title="goKeys · A" src="?option=A&screen=${current}&theme=${theme}&monitor=${query.get('monitor')==='1'?1:0}"></iframe></div>
 <div class="playbar"><div class="reviewnote">${icon('shield',16)}<span>Desktop preview · Simulated permissions and VietQR</span></div><div class="tools"><label class="extra"><input id="testExtra" type="checkbox" ${query.get('monitor')==='1'?'checked':''}>Also require Input Monitoring</label>${picker('size','Preview size',[['auto','Fit to window'],['980x720','App window · 980 × 720'],['760x560','Minimum · 760 × 560'],['1440x900','Wide · 1440 × 900']],'auto',true)}</div></div>
 </section>`;
 const frame=$('iframe'),canvas=$('.canvas');
 const size=$('#size'),mode=$('.mode');
 let dark=theme==='dark';
 const setPage=scene=>{
 const active=({donation:'support',partial:'access',monitor:'mac','monitor-on':'mac',listed:'mac',enabled:'mac','denied-panel':'panel'})[scene]||scene;
 document.querySelectorAll('[data-stage]').forEach(b=>b.setAttribute('aria-pressed',b.dataset.stage===active));
 if(innerWidth<1150)$('[data-stage="'+active+'"]')?.scrollIntoView({block:'nearest',inline:'center'});
 };
 $('#testExtra').onchange=e=>send({type:'monitor',on:e.target.checked});
 const send=msg=>frame.contentWindow.postMessage(msg,'*');
 function fit(){
 const availableW=canvas.clientWidth-40;
 const availableH=canvas.clientHeight-24;
 let [w,h]=size.value.split('x').map(Number);
 if(size.value==='auto'){
 w=Math.max(metric(canvas,'--gk-window-min'),Math.min(980,availableW));h=Math.max(metric(canvas,'--gk-window-height-min'),Math.min(720,availableH));
 }
 const scale=Math.min(1,availableW/w,availableH/h);
 frame.width=w;frame.height=h;frame.style.setProperty('--scale',scale);
 }
 const look=()=>{document.documentElement.dataset.theme=dark?'dark':'light';root.firstElementChild.dataset.dark=dark;mode.setAttribute('aria-pressed',dark)};
 root.addEventListener('click',e=>{
 const b=e.target.closest('button');if(!b)return;
 if(b.dataset.stage){send({type:'jump',scene:b.dataset.stage,keyboard:keyboardMode()});setPage(b.dataset.stage)}
 else if(b===mode){dark=!dark;look();send({type:'scheme',theme:dark?'dark':'light'})}
 else if(b.matches('.restart')){frame.src='?option=A&screen=method&theme='+(dark?'dark':'light')+'&monitor='+($('#testExtra').checked?1:0);setPage('method')}
 });
 window.onmessage=e=>{if(e.source===frame.contentWindow&&e.data?.type==='scene'&&sceneIds.includes(e.data.scene))setPage(e.data.scene)};
 window.onresize=fit;size.onchange=fit;look();setPage(current);fit();document.fonts.ready.then(fit);
}
