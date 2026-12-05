// The hello plugin's background script: one classic script, run in the
// plugin's Worker after the SDK runtime has defined `hew`.
//
// `greet` reads the model through the bus, counts its objects, and keeps a
// count of how many times it was asked in the plugin's own storage.

(function () {
  'use strict';

  // The objects a component instance places. The scene tree does not
  // descend into an instance, so its definition is asked for: its members
  // are objects, groups (asked for in turn) or nested instances.
  async function countMembers(members) {
    var n = 0;
    for (var i = 0; i < members.length; i++) {
      var m = members[i];
      if (!m) continue;
      if (m.kind === 'object') n++;
      else if (m.kind === 'group') n += await countMembers((await hew.api.query.entity({ id: m.id })).members || []);
      else if (m.kind === 'instance') n += await countInstance(m.id);
    }
    return n;
  }

  async function countInstance(id) {
    var placed = await hew.api.query.entity({ id: id });
    if (!placed || !placed.def) return 0;
    var def = await hew.api.query.entity({ id: placed.def });
    return countMembers((def && def.members) || []);
  }

  async function countObjects(nodes) {
    var n = 0;
    for (var i = 0; i < nodes.length; i++) {
      var node = nodes[i];
      if (!node) continue;
      if (node.kind === 'object') n++;
      else if (node.kind === 'instance') n += await countInstance(node.id);
      if (Array.isArray(node.members)) n += await countObjects(node.members);
    }
    return n;
  }

  hew.commands.handle('greet', async function (params) {
    var scene = await hew.api.query.scene({});
    var times = ((await hew.storage.get('times')) || 0) + 1;
    await hew.storage.set('times', times);
    var name = params && typeof params.name === 'string' && params.name !== '' ? params.name : 'Hew';
    return { greeting: 'Hello, ' + name + '!', objects: await countObjects(scene.tree || []), times: times };
  });
})();
