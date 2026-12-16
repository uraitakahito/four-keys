// 目次（左の欄）の「作る」の終わりに、操作できる ERD（figures/erd.html）への link を足す。
// ERD は Archify が描いた 1 つの HTML で、md の頁でないので SUMMARY.md には載せられない
// （載せると mdBook が md として読み、print.html に HTML をまるごと入れる）。docs/book.toml の additional-js。
(function () {
    var list = document.querySelector("mdbook-sidebar-scrollbox ol.chapter");
    if (!list) return;
    var numbers = list.querySelectorAll(":scope > li.chapter-item > .chapter-link-wrapper > a > strong");
    var last = numbers.length ? parseInt(numbers[numbers.length - 1].textContent, 10) : 0;
    var root = typeof path_to_root === "string" ? path_to_root : "";
    var item = document.createElement("li");
    item.className = "chapter-item expanded";
    var wrapper = document.createElement("span");
    wrapper.className = "chapter-link-wrapper";
    var link = document.createElement("a");
    link.href = root + "figures/erd.html";
    if (last > 0) {
        var number = document.createElement("strong");
        number.setAttribute("aria-hidden", "true");
        number.textContent = (last + 1) + ".";
        link.appendChild(number);
        link.appendChild(document.createTextNode(" "));
    }
    link.appendChild(document.createTextNode("DB の作り"));
    wrapper.appendChild(link);
    item.appendChild(wrapper);
    list.appendChild(item);
})();
