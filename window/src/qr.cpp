#include "qr.h"

#include "qrcodegen.hpp"

using qrcodegen::QrCode;
using qrcodegen::QrSegment;

namespace {

// segno 의 모드 고르기를 따름: 숫자 → 영숫자 → 바이트(ISO-8859-1, 안 되면 UTF-8).
// segno 는 Shift_JIS 한자 모드도 고르지만 주소에는 나오지 않아 옮기지 않음
QrSegment segment(const QString &text) {
    QByteArray utf8 = text.toUtf8();
    if (QrSegment::isNumeric(utf8.constData()))
        return QrSegment::makeNumeric(utf8.constData());
    if (QrSegment::isAlphanumeric(utf8.constData()))
        return QrSegment::makeAlphanumeric(utf8.constData());
    bool latin1 = true;
    for (QChar c : text)
        latin1 = latin1 && c.unicode() <= 0xFF;
    QByteArray bytes = latin1 ? text.toLatin1() : utf8;
    return QrSegment::makeBytes(std::vector<std::uint8_t>(bytes.begin(), bytes.end()));
}

using Grid = std::vector<std::vector<int>>;

// segno 의 mask_scores 를 그대로 옮김(표준 계산과 N3 세는 법이 다름)
int n3Count(const std::vector<int> &seq) {
    static const int pat[7] = {1, 0, 1, 1, 1, 0, 1};
    const int n = int(seq.size());
    auto find = [&](int from) {
        for (int i = std::max(from, 0); i + 7 <= n; ++i) {
            bool ok = true;
            for (int k = 0; k < 7 && ok; ++k)
                ok = seq[i + k] == pat[k];
            if (ok)
                return i;
        }
        return -1;
    };
    auto anyDark = [&](int a, int b) {
        for (int i = std::max(a, 0); i < std::min(b, n); ++i)
            if (seq[i])
                return true;
        return false;
    };
    int count = 0;
    int idx = find(0);
    while (idx != -1) {
        int offset = idx + 7;
        if (idx == 0 || idx == n - 7 || !anyDark(idx - 4, idx) || !anyDark(offset, offset + 4))
            count += 40;
        else
            offset = idx + 4;
        idx = find(offset);
    }
    return count;
}

int score(const Grid &m) {
    const int n = int(m.size());
    int n1 = 0, n2 = 0, n3 = 0, dark = 0;
    std::vector<int> column(n);
    for (int i = 0; i < n; ++i) {
        int rowPrev = -1, colPrev = -1, rowRun = 0, colRun = 0;
        for (int j = 0; j < n; ++j) {
            int r = m[i][j], c = m[j][i];
            column[j] = c;
            dark += r;
            if (r == rowPrev) {
                ++rowRun;
            } else {
                if (rowRun >= 5)
                    n1 += rowRun - 2;
                rowRun = 1;
            }
            if (c == colPrev) {
                ++colRun;
            } else {
                if (colRun >= 5)
                    n1 += colRun - 2;
                colRun = 1;
            }
            if (i && j && r == rowPrev && rowPrev == m[i - 1][j] && m[i - 1][j] == m[i - 1][j - 1])
                n2 += 3;
            rowPrev = r;
            colPrev = c;
        }
        n3 += n3Count(m[i]) + n3Count(column);
        if (rowRun >= 5)
            n1 += rowRun - 2;
        if (colRun >= 5)
            n1 += colRun - 2;
    }
    double percent = double(dark) / (n * n);
    int n4 = 10 * int(std::abs(percent * 100 - 50) / 5);
    return n1 + n2 + n3 + n4;
}

// segno 는 형식 정보·버전 정보 자리를 비워(밝게) 둔 채, 어두운 칸(dark module)도 밝게 두고 점수를 냄
Grid forScoring(const QrCode &qr) {
    const int n = qr.getSize();
    Grid m(n, std::vector<int>(n));
    for (int y = 0; y < n; ++y)
        for (int x = 0; x < n; ++x)
            m[y][x] = qr.getModule(x, y) ? 1 : 0;
    for (int i = 0; i < 9; ++i) {
        if (i == 6)
            continue;  // 타이밍 칸은 segno 도 남겨 둠
        m[i][8] = 0;
        m[8][i] = 0;
    }
    for (int i = 1; i < 9; ++i) {
        m[n - i][8] = 0;
        m[8][n - i] = 0;
    }
    if (qr.getVersion() >= 7) {
        for (int i = 0; i < 6; ++i)
            for (int k = 9; k <= 11; ++k) {
                m[i][n - k] = 0;
                m[n - k][i] = 0;
            }
    }
    return m;
}

// segno 의 채움을 따름. 끝맺음 뒤 길이가 이미 8의 배수여도 0 바이트를 하나 더 넣고(write_padding_bits),
// 그만큼 채움 바이트(0xEC, 0x11)가 줄어듦. 표준 구현(qrcodegen)과 마지막 바이트가 달라지는 까닭임
std::vector<std::uint8_t> codewords(const QrSegment &seg, int ver, QrCode::Ecc ecl) {
    std::vector<bool> bits;
    auto put = [&](std::uint32_t val, int len) {
        for (int i = len - 1; i >= 0; --i)
            bits.push_back((val >> i) & 1);
    };
    put(std::uint32_t(seg.getMode().getModeBits()), 4);
    put(std::uint32_t(seg.getNumChars()), seg.getMode().numCharCountBits(ver));
    bits.insert(bits.end(), seg.getData().begin(), seg.getData().end());
    const int capacity = QrCode::getNumDataCodewords(ver, ecl) * 8;
    put(0, std::min(capacity - int(bits.size()), 4));
    put(0, 8 - int(bits.size()) % 8);
    const int pads = capacity / 8 - int(bits.size()) / 8;
    for (int i = 0; i < pads; ++i)
        put(i % 2 ? 0x11 : 0xEC, 8);
    std::vector<std::uint8_t> out(capacity / 8);
    for (int i = 0; i < capacity; ++i)
        out[i >> 3] |= std::uint8_t(bits[i] << (7 - (i & 7)));
    return out;
}

}  // namespace

std::vector<std::vector<bool>> qrModules(const QString &text) {
    QrSegment seg = segment(text);
    // 버전과 오류 정정 수준(L 에서 시작해 버전이 그대로인 데까지 올림)은 segno 와 qrcodegen 이 같음
    QrCode probe = QrCode::encodeSegments({seg}, QrCode::Ecc::LOW, 1, 40, 0, true);
    const int ver = probe.getVersion();
    const QrCode::Ecc ecl = probe.getErrorCorrectionLevel();
    std::vector<std::uint8_t> data = codewords(seg, ver, ecl);
    int best = -1, bestScore = 0;
    for (int mask = 0; mask < 8; ++mask) {
        int s = score(forScoring(QrCode(ver, ecl, data, mask)));
        if (best < 0 || s < bestScore) {
            best = mask;
            bestScore = s;
        }
    }
    QrCode qr(ver, ecl, data, best);
    const int n = qr.getSize();
    std::vector<std::vector<bool>> out(n, std::vector<bool>(n));
    for (int y = 0; y < n; ++y)
        for (int x = 0; x < n; ++x)
            out[y][x] = qr.getModule(x, y);
    return out;
}
