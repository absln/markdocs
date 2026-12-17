# 引用式链接与裸地址

引用式链接把地址集中写在文末，正文里只留一个短标签：[官方文档][doc]、[源码仓库][repo]，还有大小写不敏感的写法 [官方文档][DOC]。

裸地址现在也能认：https://github.com/gpui-rs/gpui 直接出现在正文里就是链接，末尾的中文标点不会吃进去（见 https://example.com/a；下一句正常）。

不认识的标签保持原样：[这个标签没定义][nope]，定义行本身不会显示出来。

[doc]: https://example.com/docs

[repo]: https://github.com/yisier/rustgrid