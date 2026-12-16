// 줄마다 받은 글로 QR 모듈 표를 만들어 0/1 줄로 내보냄(tools/qrcompare.py 가 segno 와 견줌)
#include <QCoreApplication>
#include <QTextStream>

#include <cstdio>
#include <iostream>
#include <string>

#include "qr.h"

int main() {
    std::string line;
    while (std::getline(std::cin, line)) {
        auto m = qrModules(QString::fromUtf8(line.c_str()));
        for (auto &row : m) {
            for (bool b : row)
                std::putchar(b ? '1' : '0');
            std::putchar('\n');
        }
        std::putchar('\n');
    }
    return 0;
}
