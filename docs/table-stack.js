// 長い文の入った表に、狭い画面（電話）で 1 行ずつ縦に積むための印を付ける。見え方は docs/table.css。
// 積むと見出しの行が隠れるので、列が 3 つ以上あれば、2 列目からの欄に列の名を data-label で写し、CSS がそれを欄の上に出す
// （1 列目は箱の見出しになり、2 列の表は残りが 1 欄だけなので、名が無くても読める）。
// 短い字だけの表（DORA の段・開発の手順）は、行を見比べられるよう表のまま置く。docs/book.toml の additional-js。
(function () {
    var LONG = 60; // これより長い字の欄がある表は、電話の幅では列が細くなりすぎるか、横にはみ出す。
    document.querySelectorAll(".content main table").forEach(function (table) {
        var labels = Array.from(table.querySelectorAll("thead th"), function (th) {
            return th.textContent.trim();
        });
        var cells = Array.from(table.querySelectorAll("tbody td"));
        if (!cells.some(function (td) { return td.textContent.length > LONG; })) return;
        if (labels.length > 2) {
            cells.forEach(function (td) {
                if (td.cellIndex > 0) td.dataset.label = labels[td.cellIndex];
            });
        }
        table.classList.add("stack");
    });
})();
