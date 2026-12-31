const fs=require('node:fs'),vm=require('node:vm'),assert=require('node:assert/strict');
const html=fs.readFileSync(require('node:path').join(__dirname,'index.html'),'utf8');
const nodes={};
for(const [,id] of html.matchAll(/id="(\w+)"/g))nodes[id]={};
const nav={children:[],append(b){this.children.push(b)}};
vm.runInNewContext(html.split('<script>')[1].split('</script>')[0],{document:{getElementById:id=>nodes[id],querySelector:()=>nav,createElement:()=>({setAttribute(){}})}});
assert.equal(nav.children.length,5);
for(const [i,b] of nav.children.entries()){
 b.onclick();
 assert.equal(nodes.status.textContent,['Approval required','Action rejected','Action rejected','Approval required','Text only'][i]);
 assert.equal(nodes.actions.hidden,![0,3].includes(i));
 if(!nodes.actions.hidden){
 nodes.deny.onclick();nodes.allow.onclick();assert.equal(nodes.status.textContent,'Denied');
 nodes.reset.onclick();nodes.allow.onclick();assert.equal(nodes.status.textContent,'Approval simulated');
 }
}
console.log('5 replay cases passed');
