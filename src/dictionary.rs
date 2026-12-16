/// Built-in offline English -> Persian CS, Systems, Networking & Math dictionary
/// for instant 0ms lookups while reading technical books.
pub fn lookup_en_fa(raw: &str) -> Option<(&'static str, &'static str)> {
    let key = raw
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .to_ascii_lowercase();
    if key.len() < 2 {
        return None;
    }

    let mut candidates = vec![key.clone()];
    if key.ends_with("ies") && key.len() > 4 {
        candidates.push(format!("{}y", &key[..key.len() - 3]));
    }
    if key.ends_with("es") && key.len() > 3 {
        candidates.push(key[..key.len() - 2].to_string());
    }
    if key.ends_with('s') && key.len() > 3 {
        candidates.push(key[..key.len() - 1].to_string());
    }
    if key.ends_with("ing") && key.len() > 5 {
        candidates.push(key[..key.len() - 3].to_string());
        candidates.push(format!("{}e", &key[..key.len() - 3]));
    }
    if key.ends_with("ed") && key.len() > 4 {
        candidates.push(key[..key.len() - 2].to_string());
        candidates.push(key[..key.len() - 1].to_string());
    }

    for candidate in candidates {
        if let Some(hit) = lookup_exact(&candidate) {
            return Some(hit);
        }
    }
    None
}

fn lookup_exact(word: &str) -> Option<(&'static str, &'static str)> {
    match word {
        "pointer" => Some(("اشاره‌گر", "متغیری که آدرس حافظه را نگه می‌دارد")),
        "address" => Some(("آدرس حافظه", "نشانی یک بایت در حافظه")),
        "dereference" => Some(("ارجاع‌زدایی (*p)", "خواندن یا نوشتن مقدار در آدرس اشاره‌گر")),
        "stack" => Some(("پشته (استک)", "حافظه خودکار فریم‌های تابع")),
        "heap" => Some(("هیپ (حافظه پویا)", "حافظه تخصیص‌یافته با malloc/new")),
        "memory" => Some(("حافظه", "فضای ذخیره‌سازی داده در RAM")),
        "allocate" | "allocation" => Some(("تخصیص حافظه", "رزرو کردن بلوک حافظه")),
        "dangling" => Some(("آویزان / نامعتبر", "اشاره‌گر به حافظه آزادشده")),
        "buffer" => Some(("بافر (میان‌گیر)", "فضای موقت نگهداری داده")),
        "overflow" => Some(("سرریز", "خروج مقدار یا داده از محدوده مجاز")),
        "endianness" => Some(("ترتیب بایت‌ها", "Little-Endian در برابر Big-Endian")),
        "register" => Some(("ثبات پردازنده (رجیستر)", "حافظه بسیار سریع داخل CPU")),
        "cache" => Some(("حافظه نهان (کش)", "حافظه سریع بین CPU و RAM")),
        "kernel" => Some(("هسته سیستم‌عامل (کرنل)", "بخش مرکزی سیستم‌عامل در Ring 0")),
        "syscall" => Some(("فراخوانی سیستمی", "درخواست برنامه به هسته سیستم‌عامل")),
        "process" => Some(("فرایند (پروسس)", "برنامه در حال اجرا با فضای حافظه مستقل")),
        "thread" => Some(("ریسمان / نخ (ترد)", "واحد اجرا درون یک فرایند")),
        "scheduler" => Some(("زمان‌بند", "تعیین‌کننده نوبت اجرا روی هسته‌های CPU")),
        "descriptor" => Some(("توصیف‌گر (FD)", "عدد شاخص فایل یا سوکت در جدول کرنل")),
        "mutex" => Some(("قفل انحصاری (میوتکس)", "همگام‌سازی دسترسی یک نخ در هر لحظه")),
        "deadlock" => Some(("بن‌بست (ددلاک)", "انتظار چرخه‌ای دو نخ برای قفل‌های یکدیگر")),
        "concurrency" => Some(("هم‌روندی", "مدیریت هم‌زمان چند وظیفه")),
        "parallelism" => Some(("موازی‌سازی", "اجرای هم‌زمان روی چند هسته CPU")),
        "atomic" => Some(("اتمیک (تجزیه‌ناپذیر)", "عملیات بدون وقفه در سطح سخت‌افزار")),
        "ownership" => Some(("مالکیت (Rust)", "هر مقدار در هر لحظه یک مالک دارد")),
        "borrow" => Some(("امانت‌گیری (Borrow)", "ارجاع موقت بدون انتقال مالکیت")),
        "lifetime" => Some(("طول عمر", "بازه اعتبار یک ارجاع در حافظه")),
        "interface" => Some(("رابط (اینترفیس)", "قرارداد متدها بدون وابستگی به پیاده‌سازی")),
        "goroutine" => Some(("گوروتین", "نخ بسیار سبک در زبان Go (۲ کیلوبایت)")),
        "channel" => Some(("کانال", "مجرای ارتباط ایمن بین گوروتین‌ها")),
        "socket" => Some(("سوکت شبکه", "نقطه پایانی ارتباط TCP یا UDP")),
        "packet" => Some(("بسته شبکه (پکت)", "واحد انتقال داده در شبکه")),
        "stream" => Some(("جریان داده (استریم)", "دنباله پیوسته بایت‌ها")),
        "framing" => Some(("قاب‌بندی پیام", "جداسازی پیام‌ها در جریان بایت TCP")),
        "latency" => Some(("تأخیر", "زمان رفت‌وبرگشت یک درخواست")),
        "throughput" => Some(("توان عملیاتی", "حجم داده پردازش‌شده در واحد زمان")),
        "idempotent" => Some(("خودتوان", "تکرار درخواست بدون اثر جانبی تکراری")),
        "backpressure" => Some(("فشار معکوس", "توقف تولیدکننده هنگام پر شدن بافر مصرف‌کننده")),
        "promise" => Some(("وعده (پرامیس)", "نتیجه آینده یک عملیات ناهمگام")),
        "async" | "asynchronous" => Some(("ناهمگام", "اجرای غیرمسدودکننده")),
        "closure" => Some((
            "بستار (کلوژر)",
            "تابعی که متغیرهای محیط پیرامونش را حفظ می‌کند",
        )),
        "transaction" => Some(("تراکنش", "مجموعه عملیات همه‌یاهیچ (ACID) در دیتابیس")),
        "invariant" => Some(("ناوردای منطقی", "شرطی که در تمام مراحل الگوریتم برقرار است")),
        "recursion" => Some(("بازگشت", "فراخوانی تابع توسط خودش با شرط پایه")),
        "obsolete" => Some(("منسوخ‌شده", "قدیمی و جایگزین‌شده با روش جدیدتر")),
        "versatile" => Some(("انعطاف‌پذیر / همه‌کاره", "قابل استفاده در کاربردهای متنوع")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_exact_and_plural_terms() {
        assert_eq!(lookup_en_fa("deadlock").unwrap().0, "بن‌بست (ددلاک)");
        assert_eq!(lookup_en_fa("Pointers.").unwrap().0, "اشاره‌گر");
        assert_eq!(lookup_en_fa("versatile").unwrap().0, "انعطاف‌پذیر / همه‌کاره");
        assert!(lookup_en_fa("notarealwordxyz").is_none());
    }
}
